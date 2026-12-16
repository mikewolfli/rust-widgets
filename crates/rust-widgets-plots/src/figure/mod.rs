// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Multi-plot figure containers (feature `figure`).
//!
//! # Layer distinction (principle #49)
//!
//! * **Model/layout layer** (`figure`): a proportioned grid ([`FigureGrid`]), the figure
//!   container model ([`plot_figure::PlotFigure`]) with title/footer bands, a draggable
//!   [`FigureSplitter`], the shared-canvas model ([`parasite_plot::ParasitePlot`]) with
//!   arbitrary extra axes, fractional layouts and [`FigureExport`] for SVG output.
//! * **Control layer** (`figure` + `device_profile`): [`plot_figure_widget::PlotFigure`]
//!   and [`parasite_plot_widget::ParasitePlot`] wrap the models and re-export as the
//!   default names; the models stay reachable through their submodules.
//! * **Standalone parts** ([`scale_widget`]): [`ScaleWidget`] and [`ScaleDisplay`] are
//!   host-assembled axis components exposed through the `scale_widget` / `scale_display`
//!   capabilities; `PlotFigure` does not attach them implicitly.

pub mod axis_alignment;
pub mod export;
pub mod fractional;
pub mod grid;
pub mod parasite_plot;
#[cfg(device_profile)]
pub mod parasite_plot_widget;
pub mod plot_figure;
#[cfg(device_profile)]
pub mod plot_figure_widget;
pub mod scale_widget;
pub mod splitter;

pub use axis_alignment::{AlignAxis, AlignMode, AxisAlignment, AxisAlignmentReport, SubplotAxes};
pub use export::{figure_to_svg, FigureExport};
pub use fractional::{FractionRect, FractionalLayout};
pub use grid::{FigureError, FigureGrid};
pub use parasite_plot::{ParasiteAxis, ParasiteAxisRect, ParasiteEdge, ParasiteLayout};
#[cfg(device_profile)]
pub use parasite_plot_widget::ParasitePlot;
pub use plot_figure::FigureLayoutMode;
#[cfg(device_profile)]
pub use plot_figure_widget::PlotFigure;
pub use scale_widget::{ScaleDisplay, ScaleSide, ScaleWidget};
pub use splitter::{FigureSplitter, SplitOrientation, SPLITTER_HANDLE_RADIUS};
