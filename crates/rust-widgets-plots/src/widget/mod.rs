// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Migrated chart controls plus the new plot containers.
//!
//! # Layer distinction (principle #49)
//!
//! This is the **control layer**: widgets own `WidgetKind`, events, signals and
//! property contracts. Drawing math lives in [`crate::engine`]; the two layers are
//! connected only through the engine's public contracts.

pub mod bar_chart;
pub mod chart_surface;
pub mod heatmap;
pub mod line_chart;
pub mod mini_chart;
pub mod pie_chart;
pub mod plot2d;
pub mod radar_chart;
pub mod sparkline;

#[cfg(feature = "polar")]
pub mod polar_chart;

#[cfg(feature = "figure")]
pub mod parasite_plot;
#[cfg(feature = "figure")]
pub mod plot_figure;

#[cfg(feature = "spatial3d")]
pub mod chart3d;

pub use bar_chart::{BarChart, BarEntry};
pub use chart_surface::chart_crosshair::{ChartCrosshair, CrosshairMode};
pub use chart_surface::chart_reference_line::{
    ChartReferenceLine, ReferenceAxis, ReferenceLineSpec,
};
pub use chart_surface::ChartWidget;
pub use heatmap::{Heatmap, HeatmapCell};
pub use line_chart::LineChart;
pub use mini_chart::MiniChart;
pub use pie_chart::{PieChart, PieSlice};
pub use plot2d::Plot2D;
pub use radar_chart::RadarChart;
pub use sparkline::Sparkline;

#[cfg(feature = "spatial3d")]
pub use chart3d::Chart3D;
#[cfg(feature = "figure")]
pub use parasite_plot::ParasitePlot;
#[cfg(feature = "figure")]
pub use plot_figure::PlotFigure;
#[cfg(feature = "polar")]
pub use polar_chart::PolarChart;
