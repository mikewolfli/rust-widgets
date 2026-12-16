// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Chart drawing engine: data model, headless renderers, layout, SVG and adapter.
//!
//! # Layer distinction (principle #49)
//!
//! This module is the **engine layer**: resolution-independent drawing and data
//! contracts used by both the migrated controls and the new item framework.
//! Engine renderers named `LineChart`/`BarChart` are reached only through
//! [`charts`], never re-exported at this root, so the control-layer names stay
//! unambiguous.
//!
//! The item-composition engine ([`item`], [`mapper`], [`plot_layout`],
//! [`scale_draw`], [`legend`], [`overlay`], [`export`] and [`plot2d`]) sits beside
//! the migrated renderer ([`charts`], [`svg`], [`types`]): the migrated renderer
//! still serves the chart controls, while the item framework composes pluggable
//! [`item::PlotItem`] values into a headless [`plot2d::Plot2D`] model.
//!
//! # Control layer in this family (M17 regroup)
//!
//! Two controls live beside the model under `charts` + `device_profile`:
//! [`chart_surface`] (`ChartWidget`, `ChartCrosshair`, `ChartReferenceLine`) and
//! [`plot2d_widget`] (`Plot2D` widget wrapper). Their default re-exports are the
//! controls; the [`plot2d`] model stays reachable through its submodule path.

pub mod adapter;
#[cfg(device_profile)]
pub mod chart_surface;
pub mod charts;
pub mod export;
pub mod item;
pub mod layout;
pub mod legend;
pub mod mapper;
pub mod overlay;
pub mod paint_record;
pub mod plot2d;
#[cfg(device_profile)]
pub mod plot2d_widget;
pub mod plot_layout;
pub mod scale_draw;
pub mod session;
pub mod style_spec;
pub mod svg;
pub mod types;

pub use adapter::ChartContextAdapter;
#[cfg(device_profile)]
pub use chart_surface::{
    ChartCrosshair, ChartReferenceLine, ChartWidget, ReferenceAxis, ReferenceLineSpec,
};
pub use export::render_svg;
pub use item::{PlotItem, PlotItemRegistry};
pub use legend::{LegendEntry, LegendModel, LegendPosition, PlotLegendItem};
pub use mapper::{to_core_point, PointMapper};
pub use overlay::{OverlayPainter, OverlayStack};
pub use paint_record::{PaintCommand, PaintRecord};
pub use plot2d::PlotAxis;
#[cfg(device_profile)]
pub use plot2d_widget::Plot2D;
pub use plot_layout::{AxisGaps, PlotLayout, PlotLayoutConfig};
pub use scale_draw::{AxisKind, AxisScaleDraw, RoundScaleDraw, RoundTick, TickAxis};
pub use session::PlotSession;
pub use style_spec::{LineStyle, StyleSpec, StyleSpecError};
pub use svg::{MemoryChartContext, SvgChartContext};
pub use types::{Axis, AxisEdge, Chart, ChartContext, ChartSeries, ChartType, DataPoint};
