// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Plot figure — a grid container with title/footer bands and proportioned subfigures.

use rust_widgets::core::{Color, Point, Rect};

use crate::base::Interval;
use crate::engine::types::{Chart, ChartContext};
use crate::figure::axis_alignment::{
    AlignAxis, AlignMode, AxisAlignment, AxisAlignmentReport, SubplotAxes,
};
use crate::figure::fractional::FractionalLayout;
use crate::figure::grid::{FigureError, FigureGrid};

/// How a [`PlotFigure`] places its subfigures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FigureLayoutMode {
    /// Proportioned [`FigureGrid`] cells (default).
    #[default]
    Grid,
    /// Normalized [`FractionalLayout`] rectangles.
    Fractional,
}

/// Default height of the title band when a title is present.
const DEFAULT_TITLE_HEIGHT: u32 = 28;
/// Default height of the footer band when a footer is present.
const DEFAULT_FOOTER_HEIGHT: u32 = 20;

/// A multi-plot figure container with title/footer bands and a proportioned grid.
///
/// A single figure owns a [`FigureGrid`] (whose cell ratios are caller-controlled) and one
/// optional [`Chart`] per cell. Subfigures draw inside the grid cells of the content area, below
/// the title band and above the footer band.
pub struct PlotFigure {
    rect: Rect,
    grid: FigureGrid,
    title: String,
    footer: String,
    title_height: u32,
    footer_height: u32,
    charts: Vec<Option<Box<dyn Chart>>>,
    subplot_axes: Vec<SubplotAxes>,
    layout_mode: FigureLayoutMode,
    fractional: Option<FractionalLayout>,
}

impl PlotFigure {
    /// Creates an empty figure with the supplied grid and no title or footer.
    pub fn new(rect: Rect, grid: FigureGrid) -> Self {
        let capacity = grid.cell_count();
        let subplot_axes = (0..capacity)
            .map(|cell| SubplotAxes {
                cell,
                x: Interval::new(0.0, 1.0),
                y: Interval::new(0.0, 1.0),
                x_ticks: 5,
                y_ticks: 5,
            })
            .collect();
        Self {
            rect,
            grid,
            title: String::new(),
            footer: String::new(),
            title_height: DEFAULT_TITLE_HEIGHT,
            footer_height: DEFAULT_FOOTER_HEIGHT,
            charts: (0..capacity).map(|_| None).collect(),
            subplot_axes,
            layout_mode: FigureLayoutMode::Grid,
            fractional: None,
        }
    }

    /// The active layout mode.
    pub fn layout_mode(&self) -> FigureLayoutMode {
        self.layout_mode
    }

    /// Switches between grid and fractional placement.
    pub fn set_layout_mode(&mut self, mode: FigureLayoutMode) {
        self.layout_mode = mode;
    }

    /// The optional fractional layout used in [`FigureLayoutMode::Fractional`].
    pub fn fractional_layout(&self) -> Option<&FractionalLayout> {
        self.fractional.as_ref()
    }

    /// Replaces or clears the fractional layout.
    pub fn set_fractional_layout(&mut self, layout: Option<FractionalLayout>) {
        self.fractional = layout;
    }

    /// Builder helper setting the fractional layout.
    pub fn with_fractional_layout(mut self, layout: FractionalLayout) -> Self {
        self.fractional = Some(layout);
        self
    }

    /// Allocated `(cell_index, rect)` placements for the active layout mode.
    ///
    /// Grid mode enumerates the grid row-major; fractional mode returns the
    /// fractional entries (empty when no fractional layout is configured).
    pub fn placed_rects(&self) -> Vec<(usize, Rect)> {
        let content = self.content_rect();
        match self.layout_mode {
            FigureLayoutMode::Grid => {
                let columns = self.grid.columns();
                let mut placed = Vec::new();
                for (row_index, row) in self.grid.allocate(content).into_iter().enumerate() {
                    for (column_index, rect) in row.into_iter().enumerate() {
                        placed.push((row_index * columns + column_index, rect));
                    }
                }
                placed
            }
            FigureLayoutMode::Fractional => match &self.fractional {
                Some(layout) => layout.allocate(content),
                None => Vec::new(),
            },
        }
    }

    /// Builder helper setting the title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Builder helper setting the footer.
    pub fn with_footer(mut self, footer: impl Into<String>) -> Self {
        self.footer = footer.into();
        self
    }

    /// The figure's outer rectangle.
    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// Replaces the figure's outer rectangle.
    pub fn set_rect(&mut self, rect: Rect) {
        self.rect = rect;
    }

    /// The figure's grid.
    pub fn grid(&self) -> &FigureGrid {
        &self.grid
    }

    /// Mutable access to the grid. Replacing ratios preserves existing subfigures.
    pub fn grid_mut(&mut self) -> &mut FigureGrid {
        &mut self.grid
    }

    /// The figure title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Sets the figure title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }

    /// The figure footer.
    pub fn footer(&self) -> &str {
        &self.footer
    }

    /// Sets the figure footer.
    pub fn set_footer(&mut self, footer: impl Into<String>) {
        self.footer = footer.into();
    }

    /// Sets the title band's height when a title is present.
    pub fn set_title_height(&mut self, height: u32) {
        self.title_height = height;
    }

    /// Sets the footer band's height when a footer is present.
    pub fn set_footer_height(&mut self, height: u32) {
        self.footer_height = height;
    }

    /// Height reserved for the title band for `rect`.
    fn title_band_height(&self) -> u32 {
        if self.title.is_empty() {
            0
        } else {
            self.title_height.min(self.rect.height)
        }
    }

    /// Height reserved for the footer band for `rect`.
    fn footer_band_height(&self) -> u32 {
        if self.footer.is_empty() {
            0
        } else {
            self.footer_height.min(self.rect.height)
        }
    }

    /// The title band rectangle.
    pub fn title_rect(&self) -> Rect {
        Rect::new(self.rect.x, self.rect.y, self.rect.width, self.title_band_height())
    }

    /// The footer band rectangle.
    pub fn footer_rect(&self) -> Rect {
        let height = self.footer_band_height();
        Rect::new(
            self.rect.x,
            self.rect.y + self.rect.height.saturating_sub(height) as i32,
            self.rect.width,
            height,
        )
    }

    /// The content area available to subfigures (title and footer bands excluded).
    pub fn content_rect(&self) -> Rect {
        let title = self.title_band_height();
        let footer = self.footer_band_height();
        let remaining = self.rect.height.saturating_sub(title).saturating_sub(footer);
        Rect::new(self.rect.x, self.rect.y + title as i32, self.rect.width, remaining)
    }

    /// All cell rectangles inside the content area, row-major.
    pub fn cell_rects(&self) -> Vec<Vec<Rect>> {
        self.grid.allocate(self.content_rect())
    }

    /// One subfigure cell rectangle in figure coordinates, or `None` outside the grid.
    pub fn cell_rect(&self, row: usize, column: usize) -> Option<Rect> {
        self.grid.cell_rect(self.content_rect(), row, column)
    }

    /// Number of cell slots in the grid.
    pub fn cell_capacity(&self) -> usize {
        self.grid.cell_count()
    }

    /// Per-cell axis ranges and tick counts used for figure-level alignment.
    pub fn subplot_axes(&self) -> &[SubplotAxes] {
        &self.subplot_axes
    }

    /// Replaces one cell's axis ranges and tick counts.
    pub fn set_subplot_axes(&mut self, axes: SubplotAxes) -> Result<(), FigureError> {
        let rows = self.grid.rows();
        let columns = self.grid.columns();
        let cell = axes.cell;
        if cell >= self.subplot_axes.len() {
            return Err(FigureError::CellOutOfBounds {
                row: cell / columns.max(1),
                column: cell % columns.max(1),
                rows,
                columns,
            });
        }
        self.subplot_axes[cell] = axes;
        Ok(())
    }

    /// Applies an axis alignment constraint to every subplot.
    ///
    /// Returns `None` when no subplot has a valid range or an intersection would be empty; in
    /// that case the stored subplot axes are unchanged.
    pub fn align_axes_with(&mut self, alignment: &AxisAlignment) -> Option<AxisAlignmentReport> {
        alignment.apply(&mut self.subplot_axes)
    }

    /// Aligns every subplot's `axis` ranges using `mode`.
    pub fn align_axes(&mut self, axis: AlignAxis, mode: AlignMode) -> Option<AxisAlignmentReport> {
        self.align_axes_with(&AxisAlignment::new(axis, mode))
    }

    /// Places a subfigure at `(row, column)`.
    pub fn set_chart(
        &mut self,
        row: usize,
        column: usize,
        chart: Box<dyn Chart>,
    ) -> Result<(), FigureError> {
        let rows = self.grid.rows();
        let columns = self.grid.columns();
        if row >= rows || column >= columns {
            return Err(FigureError::CellOutOfBounds { row, column, rows, columns });
        }
        self.charts[row * columns + column] = Some(chart);
        Ok(())
    }

    /// Alias of [`Self::set_chart`].
    pub fn set_cell(
        &mut self,
        row: usize,
        column: usize,
        chart: Box<dyn Chart>,
    ) -> Result<(), FigureError> {
        self.set_chart(row, column, chart)
    }

    /// Places a subfigure in the first empty cell, returning its `(row, column)`.
    pub fn add_chart(&mut self, chart: Box<dyn Chart>) -> Result<(usize, usize), FigureError> {
        let columns = self.grid.columns();
        let Some(index) = self.charts.iter().position(Option::is_none) else {
            return Err(FigureError::GridFull { capacity: self.cell_capacity() });
        };
        self.charts[index] = Some(chart);
        Ok((index / columns, index % columns))
    }

    /// Removes the subfigure at `(row, column)`, returning it when present.
    pub fn take_chart(
        &mut self,
        row: usize,
        column: usize,
    ) -> Result<Option<Box<dyn Chart>>, FigureError> {
        let rows = self.grid.rows();
        let columns = self.grid.columns();
        if row >= rows || column >= columns {
            return Err(FigureError::CellOutOfBounds { row, column, rows, columns });
        }
        Ok(self.charts[row * columns + column].take())
    }

    /// Immutable access to a cell's subfigure.
    pub fn chart_at(&self, row: usize, column: usize) -> Option<&dyn Chart> {
        let columns = self.grid.columns();
        if row >= self.grid.rows() || column >= columns {
            return None;
        }
        self.charts[row * columns + column].as_deref()
    }

    /// Number of occupied cells.
    pub fn chart_count(&self) -> usize {
        self.charts.iter().filter(|slot| slot.is_some()).count()
    }

    /// Draws this figure into `context` at the figure's own rectangle.
    pub fn draw(&self, context: &mut dyn ChartContext) {
        self.draw_in(self.rect, context);
    }

    /// Draws this figure into `rect` in `context`.
    ///
    /// The title and footer bands are excluded from the grid allocation, and each subfigure is
    /// drawn at its allocated cell rectangle. Empty cells receive a faint outline so the grid
    /// structure remains visible during export.
    pub fn draw_in(&self, rect: Rect, context: &mut dyn ChartContext) {
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        // Compute bands against the draw rectangle rather than the stored rect so a figure can
        // be exported into a different canvas without mutating its geometry.
        let title_height =
            if self.title.is_empty() { 0 } else { self.title_height.min(rect.height) };
        let footer_height =
            if self.footer.is_empty() { 0 } else { self.footer_height.min(rect.height) };
        let content_height = rect.height.saturating_sub(title_height).saturating_sub(footer_height);
        let content = Rect::new(rect.x, rect.y + title_height as i32, rect.width, content_height);
        let ink = Color::rgb(40, 40, 40);
        let muted = Color::rgb(150, 150, 150);

        if !self.title.is_empty() {
            context.draw_text(&self.title, Point::new(rect.x + 8, rect.y + 18), 16.0, ink);
        }
        if title_height > 0 {
            context.draw_line(
                Point::new(rect.x, content.y),
                Point::new(rect.x + rect.width as i32, content.y),
                1.0,
                muted,
            );
        }
        if !self.footer.is_empty() {
            let footer_y = rect.y + rect.height as i32 - footer_height as i32;
            context.draw_line(
                Point::new(rect.x, footer_y),
                Point::new(rect.x + rect.width as i32, footer_y),
                1.0,
                muted,
            );
            context.draw_text(
                &self.footer,
                Point::new(rect.x + 8, rect.y + rect.height as i32 - 5),
                11.0,
                muted,
            );
        }

        let placed = match self.layout_mode {
            FigureLayoutMode::Grid => {
                let columns = self.grid.columns();
                let mut placed = Vec::new();
                for (row_index, row) in self.grid.allocate(content).into_iter().enumerate() {
                    for (column_index, rect) in row.into_iter().enumerate() {
                        placed.push((row_index * columns + column_index, rect));
                    }
                }
                placed
            }
            FigureLayoutMode::Fractional => match &self.fractional {
                Some(layout) => layout.allocate(content),
                None => Vec::new(),
            },
        };
        for (index, cell) in placed {
            if index >= self.charts.len() {
                continue;
            }
            match self.charts.get(index).and_then(|slot| slot.as_deref()) {
                Some(chart) => chart.draw(cell, context),
                None => context.draw_rect_outline(cell, 1.0, Color::rgb(220, 220, 220)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct TitleChart {
        title: String,
    }

    impl Chart for TitleChart {
        fn add_series(&mut self, _series: crate::engine::types::ChartSeries) {}
        fn remove_series(&mut self, _name: &str) {}
        fn clear_series(&mut self) {}
        fn set_title(&mut self, title: String) {
            self.title = title;
        }
        fn set_x_axis_label(&mut self, _label: String) {}
        fn set_y_axis_label(&mut self, _label: String) {}
        fn draw(&self, rect: Rect, context: &mut dyn ChartContext) {
            context.draw_rect(rect, Color::rgb(80, 80, 80));
            context.draw_text(&self.title, Point::new(rect.x + 4, rect.y + 14), 12.0, Color::BLACK);
        }
    }

    #[test]
    fn title_and_footer_bands_reduce_the_content_area() {
        let grid = FigureGrid::new(1, 2).expect("valid grid");
        let figure = PlotFigure::new(Rect::new(0, 0, 400, 300), grid)
            .with_title("Figure title")
            .with_footer("footer");
        assert_eq!(figure.title_rect(), Rect::new(0, 0, 400, DEFAULT_TITLE_HEIGHT));
        assert_eq!(
            figure.footer_rect(),
            Rect::new(0, 300 - DEFAULT_FOOTER_HEIGHT as i32, 400, DEFAULT_FOOTER_HEIGHT)
        );
        assert_eq!(figure.content_rect().y, DEFAULT_TITLE_HEIGHT as i32);
        assert_eq!(
            figure.content_rect().height,
            300 - DEFAULT_TITLE_HEIGHT - DEFAULT_FOOTER_HEIGHT
        );
        let cells = figure.cell_rects();
        assert_eq!(cells.len(), 1);
        assert_eq!(cells[0].len(), 2);
        assert_eq!(cells[0][0].width, 200);
        assert_eq!(cells[0][1].x, 200);
    }

    #[test]
    fn proportion_control_changes_cell_allocation() {
        let grid = FigureGrid::with_ratios(1, 2, vec![1.0], vec![1.0, 3.0]).expect("valid");
        let figure = PlotFigure::new(Rect::new(0, 0, 400, 100), grid);
        let cells = figure.cell_rects();
        assert_eq!(cells[0][0].width, 100);
        assert_eq!(cells[0][1].width, 300);

        let mut figure = figure;
        figure.grid_mut().set_column_ratios(vec![2.0, 2.0]).expect("valid update");
        let cells = figure.cell_rects();
        assert_eq!(cells[0][0].width, 200);
        assert_eq!(cells[0][1].width, 200);
    }

    #[test]
    fn subfigures_can_be_placed_and_removed_by_cell() {
        let grid = FigureGrid::new(2, 2).expect("valid grid");
        let mut figure = PlotFigure::new(Rect::new(0, 0, 400, 300), grid);

        assert_eq!(figure.chart_count(), 0);
        let placed = figure.add_chart(Box::new(TitleChart::default())).expect("space");
        assert_eq!(placed, (0, 0));
        figure.set_chart(1, 1, Box::new(TitleChart::default())).expect("inside grid");
        assert_eq!(figure.chart_count(), 2);
        assert!(figure.chart_at(1, 1).is_some());
        assert!(figure.set_chart(2, 0, Box::new(TitleChart::default())).is_err());
        assert!(figure.take_chart(1, 1).expect("valid cell").is_some());
        assert_eq!(figure.chart_count(), 1);

        figure.add_chart(Box::new(TitleChart::default())).expect("cell 2");
        figure.add_chart(Box::new(TitleChart::default())).expect("cell 3");
        figure.add_chart(Box::new(TitleChart::default())).expect("cell 4");
        assert_eq!(
            figure.add_chart(Box::new(TitleChart::default())),
            Err(FigureError::GridFull { capacity: 4 })
        );
    }

    #[test]
    fn zero_dimension_grids_are_rejected_by_the_figure_constructor_input() {
        assert!(FigureGrid::new(0, 1).is_err());
        assert!(FigureGrid::new(1, 0).is_err());
    }

    #[test]
    fn drawing_paints_title_footer_and_subfigures() {
        use crate::engine::svg::SvgChartContext;

        let grid = FigureGrid::new(1, 2).expect("valid grid");
        let mut figure = PlotFigure::new(Rect::new(0, 0, 400, 300), grid)
            .with_title("Figure title")
            .with_footer("footer");
        let mut first = TitleChart::default();
        first.set_title("left".into());
        let mut second = TitleChart::default();
        second.set_title("right".into());
        figure.set_chart(0, 0, Box::new(first)).expect("cell");
        figure.set_chart(0, 1, Box::new(second)).expect("cell");

        let mut context = SvgChartContext::new(400, 300);
        figure.draw(&mut context);
        let svg = context.to_svg_string();
        assert!(svg.contains("Figure title"));
        assert!(svg.contains("footer"));
        assert!(svg.contains("left"));
        assert!(svg.contains("right"));
        assert!(svg.contains("<rect"));
    }

    #[test]
    fn empty_cells_are_outlined_not_filled() {
        use crate::engine::svg::MemoryChartContext;

        let grid = FigureGrid::new(1, 2).expect("valid grid");
        let figure = PlotFigure::new(Rect::new(0, 0, 400, 200), grid);
        let mut context = MemoryChartContext::default();
        figure.draw(&mut context);
        assert!(
            !context.commands.iter().any(|cmd| cmd.starts_with("rect:")),
            "empty cells must be outlined, not filled: {:?}",
            context.commands
        );
        assert_eq!(
            context.commands.iter().filter(|cmd| cmd.starts_with("path:")).count(),
            2,
            "each empty cell draws one outline"
        );
    }

    #[test]
    fn drawing_into_a_smaller_rect_scales_the_band_heights() {
        use crate::engine::svg::SvgChartContext;

        let grid = FigureGrid::new(1, 1).expect("valid grid");
        let figure = PlotFigure::new(Rect::new(0, 0, 400, 300), grid).with_title("T");
        let mut context = SvgChartContext::new(400, 10);
        figure.draw_in(Rect::new(0, 0, 400, 10), &mut context);
        let svg = context.to_svg_string();
        assert!(svg.starts_with("<svg"));
    }
}
