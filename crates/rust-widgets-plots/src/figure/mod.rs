// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Multi-plot figure containers (feature `figure`).
//!
//! The figure family provides a proportioned grid ([`FigureGrid`]), the figure container itself
//! ([`PlotFigure`]) with title/footer bands, a draggable [`FigureSplitter`], the shared-canvas
//! [`ParasitePlot`] with arbitrary extra axes, and [`FigureExport`] for SVG output.

pub mod export;
pub mod grid;
pub mod parasite_plot;
pub mod plot_figure;
pub mod splitter;

pub use export::{figure_to_svg, FigureExport};
pub use grid::{FigureError, FigureGrid};
pub use parasite_plot::{
    ParasiteAxis, ParasiteAxisRect, ParasiteEdge, ParasiteLayout, ParasitePlot,
};
pub use plot_figure::PlotFigure;
pub use splitter::{FigureSplitter, SplitOrientation, SPLITTER_HANDLE_RADIUS};
