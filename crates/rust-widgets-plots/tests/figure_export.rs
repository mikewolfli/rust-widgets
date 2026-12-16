// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Figure-family integration tests: grid rejection, splitter clamping, parasite axis
//! management, and a two-subfigure SVG export snapshot.

#![cfg(feature = "figure")]

use std::path::PathBuf;

use rust_widgets::core::{Color, Point, Rect};
use rust_widgets_plots::engine::charts::{BarChart, LineChart};
use rust_widgets_plots::engine::types::{Chart, ChartSeries, DataPoint};
use rust_widgets_plots::figure::parasite_plot::ParasitePlot;
use rust_widgets_plots::figure::plot_figure::PlotFigure;
use rust_widgets_plots::figure::{
    FigureError, FigureExport, FigureGrid, FigureSplitter, ParasiteEdge, SplitOrientation,
};

fn sample_series(name: &str, values: &[(f64, f64)], color: Color) -> ChartSeries {
    ChartSeries {
        name: name.to_string(),
        data: values.iter().map(|(x, y)| DataPoint { x: *x, y: *y, label: None }).collect(),
        color,
        visible: true,
    }
}

fn two_subfigure() -> PlotFigure {
    let grid = FigureGrid::with_ratios(1, 2, vec![1.0], vec![1.0, 1.0]).expect("valid grid");
    let mut figure = PlotFigure::new(Rect::new(0, 0, 720, 360), grid)
        .with_title("Figure Export")
        .with_footer("two subfigures rendered through engine::export::render_svg");

    let mut line = LineChart::new();
    line.set_title("Line".to_string());
    line.set_x_axis_label("x".to_string());
    line.set_y_axis_label("y".to_string());
    line.add_series(sample_series(
        "signal",
        &[(0.0, 1.0), (1.0, 3.0), (2.0, 2.0), (3.0, 5.0), (4.0, 4.0)],
        Color::rgb(31, 119, 180),
    ));

    let mut bar = BarChart::new();
    bar.set_title("Bars".to_string());
    bar.set_x_axis_label("category".to_string());
    bar.set_y_axis_label("count".to_string());
    bar.add_series(sample_series(
        "counts",
        &[(0.0, 4.0), (1.0, 7.0), (2.0, 5.0), (3.0, 9.0)],
        Color::rgb(214, 39, 40),
    ));

    figure.set_chart(0, 0, Box::new(line)).expect("left cell");
    figure.set_chart(0, 1, Box::new(bar)).expect("right cell");
    figure
}

#[test]
fn figure_grid_rejects_zero_rows_and_columns() {
    assert_eq!(FigureGrid::new(0, 3), Err(FigureError::ZeroDimensions { rows: 0, columns: 3 }));
    assert_eq!(FigureGrid::new(3, 0), Err(FigureError::ZeroDimensions { rows: 3, columns: 0 }));
    let grid = FigureGrid::with_ratios(2, 2, vec![1.0, 2.0], vec![1.0, 3.0]).expect("valid grid");
    let cells = grid.allocate(Rect::new(0, 0, 400, 300));
    assert_eq!(cells[0][0].width, 100);
    assert_eq!(cells[0][1].width, 300);
    assert_eq!(cells[0][0].height, 100);
    assert_eq!(cells[1][0].height, 200);
}

#[test]
fn splitter_drag_clamps_to_minimum_and_maximum() {
    let mut splitter =
        FigureSplitter::with_area(SplitOrientation::Horizontal, Rect::new(0, 0, 400, 200));
    splitter.set_ratio_bounds(0.25, 0.75);
    assert!(splitter.begin_drag(Point::new(200, 100)));
    splitter.drag_to(Point::new(390, 100));
    assert_eq!(splitter.ratio(), 0.75);
    splitter.drag_to(Point::new(10, 100));
    assert_eq!(splitter.ratio(), 0.25);
    splitter.end_drag();
    assert!(!splitter.is_dragging());
    let (left, right) = splitter.panes(Rect::new(0, 0, 400, 200));
    assert_eq!(left.width, 100);
    assert_eq!(right.width, 300);
    assert_eq!(left.x + left.width as i32, right.x);
}

#[test]
fn parasite_plot_manages_host_axes_and_shared_canvas() {
    let mut parasite = ParasitePlot::new(Rect::new(0, 0, 400, 300));
    parasite.set_gutter_width(30);
    let left_a = parasite.attach_axis(ParasiteEdge::Left, "left-a");
    let left_b = parasite.attach_axis(ParasiteEdge::Left, "left-b");
    let right = parasite.attach_axis_with_range(ParasiteEdge::Right, "right", 0.0, 50.0);
    let bottom = parasite.attach_axis(ParasiteEdge::Bottom, "bottom");

    let layout = parasite.layout();
    assert_eq!(layout.canvas, Rect::new(60, 0, 310, 270));
    assert_eq!(layout.axes.len(), 4);
    let rect_for = |id: usize| {
        layout
            .axes
            .iter()
            .find(|placed| placed.id == id)
            .map(|placed| placed.rect)
            .expect("axis placed")
    };
    assert_eq!(rect_for(left_a), Rect::new(30, 0, 30, 270));
    assert_eq!(rect_for(left_b), Rect::new(0, 0, 30, 270));
    assert_eq!(rect_for(right), Rect::new(370, 0, 30, 270));
    assert_eq!(rect_for(bottom), Rect::new(60, 270, 310, 30));

    assert_eq!(parasite.axis(right).expect("attached").maximum, 50.0);
    assert!(parasite.remove_axis(left_a));
    assert!(!parasite.has_axis(left_a));
    assert!(parasite.has_axis(left_b));
    assert_eq!(parasite.axis_count(), 3);
    assert_eq!(parasite.canvas_rect(), Rect::new(30, 0, 340, 270));
}

#[test]
fn figure_export_snapshot_has_two_subfigures() {
    let figure = two_subfigure();
    let svg = FigureExport::new(720, 360).render_figure(&figure);
    assert!(svg.starts_with("<svg"));
    assert!(svg.contains("Figure Export"));
    assert!(svg.contains("Line"));
    assert!(svg.contains("Bars"));
    assert!(svg.contains("two subfigures"));
    assert_eq!(svg, FigureExport::new(720, 360).render_svg(&figure));

    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots/plots/figure_export.svg");
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create snapshot directory");
        }
        std::fs::write(&path, &svg).expect("write snapshot");
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!("cannot read snapshot {}: {error}; run with UPDATE_SNAPSHOTS=1", path.display())
    });
    assert_eq!(svg, expected, "figure export SVG differs from snapshot {}", path.display());
}

#[test]
fn multi_figure_export_renders_every_figure() {
    let first = two_subfigure();
    let second =
        PlotFigure::new(Rect::new(0, 0, 360, 180), FigureGrid::new(1, 1).expect("valid grid"))
            .with_title("Second Figure");
    let exporter = FigureExport::new(720, 360);
    let svg = exporter.render_figures(&[first, second], 2);
    assert_eq!(svg.matches("<svg").count(), 1);
    assert!(svg.contains("Figure Export"));
    assert!(svg.contains("Second Figure"));
}
