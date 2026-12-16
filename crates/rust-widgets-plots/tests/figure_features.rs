// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Figure-family feature tests: fractional layouts, standalone scale parts and
//! axis alignment constraints, plus their SVG snapshots.

#![cfg(feature = "figure")]

use std::path::PathBuf;

use rust_widgets::core::Rect;
use rust_widgets_plots::base::Interval;
use rust_widgets_plots::engine::svg::SvgChartContext;
use rust_widgets_plots::figure::plot_figure::PlotFigure;
use rust_widgets_plots::figure::{
    AlignAxis, AlignMode, AxisAlignment, FigureGrid, FigureLayoutMode, FractionRect,
    FractionalLayout, ScaleDisplay, ScaleSide, ScaleWidget, SubplotAxes,
};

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
fn fractional_layout_and_grid_coexist_in_plot_figure() {
    let grid = FigureGrid::new(1, 2).expect("grid");
    let mut figure = PlotFigure::new(Rect::new(0, 0, 400, 200), grid).with_title("Fractional");
    assert_eq!(figure.layout_mode(), FigureLayoutMode::Grid);
    let grid_cells = figure.placed_rects();
    assert_eq!(grid_cells.len(), 2);
    assert_eq!(grid_cells[0].1.width, 200);

    let mut fractional = FractionalLayout::new();
    fractional.insert(0, FractionRect::new(0.0, 0.0, 0.5, 1.0).expect("valid"));
    fractional.insert(1, FractionRect::new(0.5, 0.5, 0.5, 0.5).expect("valid"));
    figure.set_fractional_layout(Some(fractional));
    figure.set_layout_mode(FigureLayoutMode::Fractional);
    assert_eq!(figure.layout_mode(), FigureLayoutMode::Fractional);
    assert_eq!(figure.fractional_layout().map(|layout| layout.len()), Some(2));
    let placed = figure.placed_rects();
    let content_y = figure.content_rect().y;
    let content_height = figure.content_rect().height;
    assert_eq!(placed[0], (0, Rect::new(0, content_y, 200, content_height)));
    assert_eq!(
        placed[1].1,
        Rect::new(
            200,
            content_y + (content_height / 2) as i32,
            200,
            content_height - content_height / 2,
        )
    );
    figure.set_layout_mode(FigureLayoutMode::Grid);
    assert_eq!(figure.placed_rects()[0].1.width, 200);
    assert!(figure.placed_rects()[1].1.x == 200);
    // Switching to fractional without a layout yields no placements.
    figure.set_fractional_layout(None);
    figure.set_layout_mode(FigureLayoutMode::Fractional);
    assert!(figure.placed_rects().is_empty());
}

#[test]
fn scale_widget_and_display_layouts_snapshots() {
    let widget = ScaleWidget::new("Temperature", ScaleSide::Left, Interval::new(0.0, 100.0))
        .with_tick_count(4);
    let (title, area) = widget.layout(Rect::new(10, 10, 140, 120));
    assert_eq!(title.height, 18);
    assert_eq!(area.height, 102);
    assert_eq!(widget.tick_labels().len(), 5);

    let mut svg = SvgChartContext::new(160, 140);
    widget.draw(&mut svg, Rect::new(10, 10, 140, 120));
    assert_snapshot("scale_widget", &svg.to_svg_string());

    let display = ScaleDisplay::new("Read only", ScaleSide::Bottom, Interval::new(0.0, 5.0));
    assert!(display.is_read_only());
    let mut svg = SvgChartContext::new(160, 80);
    display.draw(&mut svg, Rect::new(10, 10, 140, 60));
    assert_snapshot("scale_display", &svg.to_svg_string());
}

#[cfg(device_profile)]
#[test]
fn scale_widget_and_display_mount_through_the_capability_factory() {
    use rust_widgets::widget::capability::types::CapabilityValue;
    use rust_widgets::widget::capability::WidgetFactory;
    use rust_widgets::widget::draw_bridge::draw_of;
    use rust_widgets::widget::svg::render_widget_to_svg;

    let factory = WidgetFactory::new_with_extensions(&[rust_widgets_plots::install])
        .expect("plots install must succeed");
    let rect = Rect::new(0, 0, 160, 140);

    let mut scale = factory.create("scale_widget", rect, "").expect("scale_widget mounts");
    assert_eq!(scale.kind(), rust_widgets::widget::WidgetKind::Panel);
    assert_eq!(scale.geometry(), rect);
    assert_eq!(
        factory.read_property(scale.as_ref(), "title"),
        Ok(CapabilityValue::String("Scale".to_string()))
    );
    assert_eq!(factory.read_property(scale.as_ref(), "tick_count"), Ok(CapabilityValue::UInt(5)));
    factory
        .write_property(scale.as_mut(), "title", CapabilityValue::String("Temperature".into()))
        .expect("title writable");
    factory
        .write_property(scale.as_mut(), "maximum", CapabilityValue::Float(100.0))
        .expect("maximum writable");
    assert_eq!(
        factory.read_property(scale.as_ref(), "title"),
        Ok(CapabilityValue::String("Temperature".to_string()))
    );
    let drawable = draw_of(scale.as_mut()).expect("scale widget exposes the draw bridge");
    let svg = render_widget_to_svg(drawable, rect);
    assert!(svg.starts_with("<svg"), "scale widget renders an SVG document");
    assert!(svg.contains("</svg>"), "scale widget closes its SVG document");
    assert!(svg.len() > 200, "scale widget paints ticks and labels, not a blank frame");

    let mut display = factory.create("scale_display", rect, "").expect("scale_display mounts");
    assert_eq!(display.kind(), rust_widgets::widget::WidgetKind::Panel);
    assert_eq!(display.geometry(), rect);
    assert_eq!(
        factory.read_property(display.as_ref(), "read_only"),
        Ok(CapabilityValue::Bool(true))
    );
    let drawable = draw_of(display.as_mut()).expect("scale display exposes the draw bridge");
    let svg = render_widget_to_svg(drawable, rect);
    assert!(svg.starts_with("<svg"));
    assert!(svg.contains("</svg>"));
    assert!(svg.len() > 200);
}

#[test]
fn axis_alignment_matches_expected_ranges() {
    let mut axes = vec![
        SubplotAxes {
            cell: 0,
            x: Interval::new(0.0, 10.0),
            y: Interval::new(0.0, 2.0),
            x_ticks: 3,
            y_ticks: 2,
        },
        SubplotAxes {
            cell: 1,
            x: Interval::new(5.0, 20.0),
            y: Interval::new(1.0, 4.0),
            x_ticks: 5,
            y_ticks: 4,
        },
    ];
    let union = AxisAlignment::new(AlignAxis::X, AlignMode::Union).with_ticks(4);
    let report = union.apply(&mut axes).expect("union alignment");
    assert_eq!(report.aligned, Interval::new(0.0, 20.0));
    assert_eq!(report.changed, vec![0, 1]);
    assert!(axes.iter().all(|axis| axis.x == Interval::new(0.0, 20.0)));
    assert!(axes.iter().all(|axis| axis.x_ticks == 4));
    let intersection = AxisAlignment::new(AlignAxis::Y, AlignMode::Intersection);
    let report = intersection.apply(&mut axes).expect("intersection");
    assert_eq!(report.aligned, Interval::new(1.0, 2.0));
}
