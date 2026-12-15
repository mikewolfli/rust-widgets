// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Multi-figure export through the engine's SVG backend.
//!
//! [`FigureExport`] renders one [`PlotFigure`] or a sequence of figures into an SVG document.
//! The figures are placed into the canvas through [`PlotFigure::draw_in`], so the figure keeps
//! its own grid ratios while the export controls the overall canvas size.

use rust_widgets::core::{Color, Rect};

use crate::engine::export::render_svg;
use crate::engine::types::ChartContext;
use crate::figure::grid::FigureGrid;
use crate::figure::plot_figure::PlotFigure;

/// Exports one or more [`PlotFigure`] values to SVG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FigureExport {
    width: u32,
    height: u32,
}

impl Default for FigureExport {
    fn default() -> Self {
        Self::new(800, 600)
    }
}

impl FigureExport {
    /// Creates an exporter with a canvas of `width x height` pixels.
    pub fn new(width: u32, height: u32) -> Self {
        Self { width: width.max(1), height: height.max(1) }
    }

    /// Canvas width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Canvas height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Sets the canvas size. Both dimensions are raised to at least one.
    pub fn set_size(&mut self, width: u32, height: u32) {
        self.width = width.max(1);
        self.height = height.max(1);
    }

    /// Renders one figure into an SVG document.
    pub fn render_figure(&self, figure: &PlotFigure) -> String {
        self.render_with(|context| {
            context.draw_rect(Rect::new(0, 0, self.width, self.height), Color::WHITE);
            figure.draw_in(Rect::new(0, 0, self.width, self.height), context);
        })
    }

    /// Alias of [`Self::render_figure`].
    pub fn render_svg(&self, figure: &PlotFigure) -> String {
        self.render_figure(figure)
    }

    /// Writes one rendered figure to `path`.
    pub fn export_figure(&self, figure: &PlotFigure, path: &str) -> std::io::Result<()> {
        std::fs::write(path, self.render_figure(figure))
    }

    /// Alias of [`Self::export_figure`].
    pub fn export_svg(&self, figure: &PlotFigure, path: &str) -> std::io::Result<()> {
        self.export_figure(figure, path)
    }

    /// Renders several figures into one SVG document arranged in a grid.
    ///
    /// `columns` is clamped to at least one and at most the number of figures; the rows are
    /// derived from the figure count. Empty input renders an empty white canvas.
    pub fn render_figures(&self, figures: &[PlotFigure], columns: usize) -> String {
        let columns = columns.max(1).min(figures.len().max(1));
        let rows = figures.len().div_ceil(columns).max(1);
        let grid = FigureGrid::new(rows, columns).expect("rows and columns are positive");
        let cells = grid.allocate(Rect::new(0, 0, self.width, self.height));
        self.render_with(|context| {
            context.draw_rect(Rect::new(0, 0, self.width, self.height), Color::WHITE);
            for (index, figure) in figures.iter().enumerate() {
                let row = index / columns;
                let column = index % columns;
                if let Some(cell) = cells.get(row).and_then(|cells| cells.get(column)) {
                    figure.draw_in(*cell, context);
                }
            }
        })
    }

    /// Writes several figures, arranged in a grid, to `path`.
    pub fn export_figures(
        &self,
        figures: &[PlotFigure],
        columns: usize,
        path: &str,
    ) -> std::io::Result<()> {
        std::fs::write(path, self.render_figures(figures, columns))
    }

    /// Alias of [`Self::export_figures`].
    pub fn export_multi(
        &self,
        figures: &[PlotFigure],
        columns: usize,
        path: &str,
    ) -> std::io::Result<()> {
        self.export_figures(figures, columns, path)
    }

    fn render_with<F>(&self, draw: F) -> String
    where
        F: FnOnce(&mut dyn ChartContext),
    {
        render_svg(self.width, self.height, draw)
    }
}

/// Convenience free function rendering one figure through [`FigureExport`].
pub fn figure_to_svg(figure: &PlotFigure, width: u32, height: u32) -> String {
    FigureExport::new(width, height).render_figure(figure)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_widgets::core::Point;

    #[derive(Default)]
    struct BoxChart;

    impl crate::engine::types::Chart for BoxChart {
        fn add_series(&mut self, _series: crate::engine::types::ChartSeries) {}
        fn remove_series(&mut self, _name: &str) {}
        fn clear_series(&mut self) {}
        fn set_title(&mut self, _title: String) {}
        fn set_x_axis_label(&mut self, _label: String) {}
        fn set_y_axis_label(&mut self, _label: String) {}
        fn draw(&self, rect: Rect, context: &mut dyn ChartContext) {
            context.draw_rect(rect, Color::rgb(60, 60, 60));
            context.draw_line(
                Point::new(rect.x, rect.y),
                Point::new(rect.x + rect.width as i32, rect.y + rect.height as i32),
                1.0,
                Color::rgb(20, 120, 220),
            );
        }
    }

    fn sample_figure(width: u32, height: u32) -> PlotFigure {
        let grid = FigureGrid::new(1, 2).expect("grid");
        let mut figure = PlotFigure::new(Rect::new(0, 0, width, height), grid)
            .with_title("Two subfigures")
            .with_footer("exported by FigureExport");
        figure.set_chart(0, 0, Box::new(BoxChart)).expect("cell");
        figure.set_chart(0, 1, Box::new(BoxChart)).expect("cell");
        figure
    }

    #[test]
    fn canvas_size_is_never_zero() {
        let exporter = FigureExport::new(0, 0);
        assert_eq!(exporter.width(), 1);
        assert_eq!(exporter.height(), 1);
        let mut exporter = exporter;
        exporter.set_size(320, 200);
        assert_eq!((exporter.width(), exporter.height()), (320, 200));
    }

    #[test]
    fn render_figure_produces_an_svg_with_both_subfigures() {
        let figure = sample_figure(400, 240);
        let exporter = FigureExport::new(400, 240);
        let svg = exporter.render_figure(&figure);
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>\n"));
        assert!(svg.contains("Two subfigures"));
        assert!(svg.contains("exported by FigureExport"));
        // Two subfigures each draw a line and a rect; plus background rect and separators.
        assert!(svg.matches("<line").count() >= 3);
        assert!(svg.matches("<rect").count() >= 3);
    }

    #[test]
    fn multi_figure_export_arranges_figures_in_a_grid() {
        let exporter = FigureExport::new(400, 400);
        let first = sample_figure(200, 200);
        let second = sample_figure(200, 200);
        let svg = exporter.render_figures(&[first, second], 2);
        assert!(svg.starts_with("<svg"));
        assert_eq!(svg.matches("Two subfigures").count(), 2);

        let empty = exporter.render_figures(&[], 0);
        assert!(empty.starts_with("<svg"));
        assert!(empty.contains("<rect"));
    }

    #[test]
    fn export_writes_the_svg_document_to_disk() {
        let figure = sample_figure(200, 120);
        let exporter = FigureExport::new(200, 120);
        let path = std::env::temp_dir()
            .join(format!("rust_widgets_plots_figure_export_{}.svg", std::process::id()));
        let path_text = path.to_string_lossy().into_owned();
        exporter.export_figure(&figure, &path_text).expect("write svg");
        let written = std::fs::read_to_string(&path).expect("read svg");
        assert_eq!(written, exporter.render_figure(&figure));
        std::fs::remove_file(&path).ok();

        let multi_path = std::env::temp_dir()
            .join(format!("rust_widgets_plots_figure_multi_{}.svg", std::process::id()));
        let multi_text = multi_path.to_string_lossy().into_owned();
        exporter
            .export_figures(&[sample_figure(200, 120), sample_figure(200, 120)], 1, &multi_text)
            .expect("write multi svg");
        let multi = std::fs::read_to_string(&multi_path).expect("read multi svg");
        assert_eq!(multi.matches("Two subfigures").count(), 2);
        std::fs::remove_file(&multi_path).ok();
    }

    #[test]
    fn convenience_function_matches_the_exporter() {
        let figure = sample_figure(300, 180);
        let exporter = FigureExport::new(300, 180);
        assert_eq!(figure_to_svg(&figure, 300, 180), exporter.render_figure(&figure));
    }
}
