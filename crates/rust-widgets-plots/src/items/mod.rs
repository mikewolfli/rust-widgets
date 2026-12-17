// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! 2D plot item family built on [`crate::base`] and [`crate::engine`].
//!
//! # Layer distinction (principle #49)
//!
//! * **Item layer** (`charts`): each item owns its configuration and data model,
//!   implements [`crate::engine::item::PlotItem`], and draws through a
//!   [`crate::engine::mapper::PointMapper`] into a
//!   [`crate::engine::types::ChartContext`]. Shared helpers live in the private
//!   `util` module, and the symbol family has a single definition in [`symbols`].
//! * **Control layer** (`charts` + `device_profile`): the migrated chart controls
//!   [`LineChart`], [`BarChart`], [`Heatmap`], [`Sparkline`] and [`MiniChart`] own
//!   `WidgetKind`, events, signals and property contracts; their drawing math is
//!   delegated to the item and engine layers.

pub mod annotation;
pub mod axis_tag;
#[cfg(device_profile)]
pub mod bar_chart;
pub mod bars;
pub mod box_plot;
pub mod bullet;
pub mod color_bar;
pub mod contour;
pub mod curve;
pub mod data_access;
pub mod digital_curve;
#[cfg(feature = "interact")]
pub mod drag_annotation;
pub mod grid;
#[cfg(device_profile)]
pub mod heatmap;
pub mod hexbin;
pub mod histogram;
pub mod histogram2d;
pub mod image;
pub mod interval_curve;
#[cfg(device_profile)]
pub mod line_chart;
pub mod marker;
#[cfg(device_profile)]
pub mod mini_chart;
pub mod multi_bar;
pub mod paint_record;
pub mod preset;
pub mod realtime;
pub mod shape;
#[cfg(device_profile)]
pub mod sparkline;
pub mod spectro_curve;
pub mod spectrogram;
pub mod stacked_area;
pub mod style_palette;
pub mod svg_image;
pub mod symbols;
pub mod text_label;
pub mod theme;
pub mod trading;
pub mod value_tracker;
pub mod vector_field;
pub mod violin;
pub mod waterfall;
pub mod zone;

mod util;

pub use annotation::AnnotationItem;
pub use axis_tag::{AxisTagAnchor, AxisTagItem};
#[cfg(device_profile)]
pub use bar_chart::{BarChart, BarEntry};
pub use bars::{BarSeries, BarsItem};
pub use box_plot::{BoxPlotItem, BoxSample, BoxStats};
pub use bullet::{BulletChartItem, BulletRange};
pub use color_bar::{ColorBarItem, ColorBarOrientation, ColorBarPosition};
pub use contour::ContourItem;
pub use curve::{CurveItem, CurveStyle};
pub use data_access::{ItemDataAccess, ItemKind, ItemSample};
pub use digital_curve::DigitalCurveItem;
#[cfg(feature = "interact")]
pub use drag_annotation::{DragLineAnnotation, DragPointAnnotation, DragRectAnnotation};
pub use grid::{AxisOrientation, AxisScaleItem, GridItem};
#[cfg(device_profile)]
pub use heatmap::{Heatmap, HeatmapCell};
pub use hexbin::HexbinItem;
pub use histogram::{HistogramItem, HistogramNormalization, HistogramStyle};
pub use histogram2d::Histogram2DItem;
pub use image::{ImageData, ImageItem};
pub use interval_curve::{IntervalCurveItem, IntervalCurveStyle, IntervalPoint};
#[cfg(device_profile)]
pub use line_chart::LineChart;
pub use marker::{ArrowMarkerItem, Marker, MarkerItem};
#[cfg(device_profile)]
pub use mini_chart::MiniChart;
pub use multi_bar::MultiBarItem;
pub use paint_record::PaintRecordItem;
pub use preset::ItemPresetFactory;
pub use shape::{ShapeItem, ShapeKind};
#[cfg(device_profile)]
pub use sparkline::Sparkline;
pub use spectro_curve::{SpectroCurveItem, SpectroPoint};
pub use spectrogram::{SpectrogramItem, SpectrogramMode};
pub use stacked_area::{StackedAreaItem, StackedSeries};
pub use style_palette::{PaletteApplyReport, StylePalette, StyleRole, StyleableItem};
pub use svg_image::{parse_svg_document, SvgImageError, SvgImageItem};
pub use symbols::{BarSymbol, IntervalBar, MarkerSymbol, VectorSymbol};
pub use text_label::{TextAlignment, TextLabelItem};
pub use theme::PlotTheme;
pub use trading::{OhlcSample, TradingItem, TradingStyle};
pub use value_tracker::ValueTracker;
pub use vector_field::{VectorFieldItem, VectorSample};
pub use violin::{ViolinItem, ViolinSample};
pub use waterfall::WaterfallItem;
pub use zone::ZoneItem;
