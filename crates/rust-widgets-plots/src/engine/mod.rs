// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Chart drawing engine: data model, headless renderers, layout, SVG and adapter.
//!
//! # Layer distinction (principle #49)
//!
//! This module is the **engine layer**: resolution-independent drawing and data
//! contracts used by both the migrated controls and the new item framework. The
//! controls live in [`crate::widget`]. Engine renderers named `LineChart`/`BarChart`
//! are reached only through [`charts`], never re-exported at this root, so the
//! control-layer names stay unambiguous.
//!
//! The item-composition engine ([`item`], [`mapper`], [`plot_layout`],
//! [`scale_draw`], [`legend`], [`overlay`], [`export`] and [`plot2d`]) sits beside
//! the migrated renderer ([`charts`], [`svg`], [`types`]): the migrated renderer
//! still serves the chart controls, while the item framework composes pluggable
//! [`item::PlotItem`] values into a headless [`plot2d::Plot2D`].

pub mod adapter;
pub mod charts;
pub mod export;
pub mod item;
pub mod layout;
pub mod legend;
pub mod mapper;
pub mod overlay;
pub mod plot2d;
pub mod plot_layout;
pub mod scale_draw;
pub mod svg;
pub mod types;

pub use adapter::ChartContextAdapter;
pub use export::render_svg;
pub use item::{PlotItem, PlotItemRegistry};
pub use legend::{LegendEntry, LegendModel, LegendPosition, PlotLegendItem};
pub use mapper::{to_core_point, PointMapper};
pub use overlay::{OverlayPainter, OverlayStack};
pub use plot2d::{Plot2D, PlotAxis};
pub use plot_layout::{AxisGaps, PlotLayout, PlotLayoutConfig};
pub use scale_draw::{AxisScaleDraw, RoundScaleDraw, RoundTick, TickAxis};
pub use svg::{MemoryChartContext, SvgChartContext};
pub use types::{Axis, AxisEdge, Chart, ChartContext, ChartSeries, ChartType, DataPoint};
