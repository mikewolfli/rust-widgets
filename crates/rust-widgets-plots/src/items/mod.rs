// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 2D plot item family built on [`crate::base`] and [`crate::engine`].
//!
//! Each item owns its configuration and data model, implements
//! [`crate::engine::item::PlotItem`], and draws through a
//! [`crate::engine::mapper::PointMapper`] into a
//! [`crate::engine::types::ChartContext`]. Shared helpers live in the private
//! `util` module, and the symbol family has a single definition in [`symbols`].

pub mod bars;
pub mod box_plot;
pub mod curve;
pub mod grid;
pub mod histogram;
pub mod interval_curve;
pub mod marker;
pub mod shape;
pub mod spectro_curve;
pub mod spectrogram;
pub mod symbols;
pub mod trading;
pub mod vector_field;
pub mod zone;

mod util;

pub use bars::{BarSeries, BarsItem};
pub use box_plot::{BoxPlotItem, BoxSample, BoxStats};
pub use curve::{CurveItem, CurveStyle};
pub use grid::{AxisOrientation, AxisScaleItem, GridItem};
pub use histogram::HistogramItem;
pub use interval_curve::{IntervalCurveItem, IntervalCurveStyle, IntervalPoint};
pub use marker::{ArrowMarkerItem, Marker, MarkerItem};
pub use shape::{ShapeItem, ShapeKind};
pub use spectro_curve::{SpectroCurveItem, SpectroPoint};
pub use spectrogram::{SpectrogramItem, SpectrogramMode};
pub use symbols::{BarSymbol, IntervalBar, MarkerSymbol, VectorSymbol};
pub use trading::{OhlcSample, TradingItem, TradingStyle};
pub use vector_field::{VectorFieldItem, VectorSample};
pub use zone::ZoneItem;
