// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Capability schemas for the plot container controls and plain parts.

use rust_widgets::widget::capability::{
    EventPayloadShape as S, EventSchema, PropertySchema, PropertyValueKind, PropertyValueKind as K,
};

pub(crate) const PLOT2D_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("title", PropertyValueKind::String, true, true),
    PropertySchema::new("item_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("grid_enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_axes", PropertyValueKind::Bool, true, true),
    PropertySchema::new("legend_visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("x_label", PropertyValueKind::String, true, true),
    PropertySchema::new("y_label", PropertyValueKind::String, true, true),
    PropertySchema::new("x_min", PropertyValueKind::Float, true, true),
    PropertySchema::new("x_max", PropertyValueKind::Float, true, true),
    PropertySchema::new("y_min", PropertyValueKind::Float, true, true),
    PropertySchema::new("y_max", PropertyValueKind::Float, true, true),
    PropertySchema::new("x_tick_count", PropertyValueKind::UInt, true, true),
    PropertySchema::new("y_tick_count", PropertyValueKind::UInt, true, true),
    PropertySchema::enumerated("x_axis_kind", true, true, &["linear", "log", "date"]),
    PropertySchema::enumerated("y_axis_kind", true, true, &["linear", "log", "date"]),
    PropertySchema::new("legend_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("crosshair_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("tooltip_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("data_table_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("zoom_strip_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("axis_picker_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("binding_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("interactions_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];
#[cfg(feature = "polar")]
pub(crate) const POLAR_CHART_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("title", PropertyValueKind::String, true, true),
    PropertySchema::new("item_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("radial_min", PropertyValueKind::Float, true, true),
    PropertySchema::new("radial_max", PropertyValueKind::Float, true, true),
    PropertySchema::new("angular_min", PropertyValueKind::Float, true, true),
    PropertySchema::new("angular_max", PropertyValueKind::Float, true, true),
    PropertySchema::new("radial_ticks", PropertyValueKind::UInt, true, true),
    PropertySchema::new("angular_ticks", PropertyValueKind::UInt, true, true),
    PropertySchema::new("margin", PropertyValueKind::Float, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];
#[cfg(feature = "figure")]
pub(crate) const PLOT_FIGURE_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("title", PropertyValueKind::String, true, true),
    PropertySchema::new("chart_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("row_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("column_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("row_ratios", PropertyValueKind::NumberList, true, true),
    PropertySchema::new("column_ratios", PropertyValueKind::NumberList, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];
#[cfg(feature = "figure")]
pub(crate) const PARASITE_PLOT_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("title", PropertyValueKind::String, true, true),
    PropertySchema::new("axis_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("has_hovered_axis", PropertyValueKind::Bool, true, false),
    PropertySchema::new("dragging_axis", PropertyValueKind::Bool, true, false),
    PropertySchema::new("gutter_width", PropertyValueKind::UInt, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

pub(crate) const EV_PLOT2D: &[EventSchema] = &[
    EventSchema { name: "view_changed", payload: Some(K::Float), shape: Some(S::Tuple4) },
    EventSchema { name: "item_hovered", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "item_clicked", payload: Some(K::UInt), shape: Some(S::Scalar) },
];

#[cfg(feature = "polar")]
pub(crate) const EV_POLAR_CHART: &[EventSchema] = &[
    EventSchema { name: "view_changed", payload: Some(K::Float), shape: Some(S::Tuple4) },
    EventSchema { name: "item_hovered", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "item_clicked", payload: Some(K::UInt), shape: Some(S::Scalar) },
];

#[cfg(feature = "figure")]
pub(crate) const EV_PLOT_FIGURE: &[EventSchema] =
    &[EventSchema { name: "subplot_activated", payload: Some(K::UInt), shape: Some(S::Scalar) }];
#[cfg(feature = "figure")]
pub(crate) const EV_PARASITE_PLOT: &[EventSchema] = &[
    EventSchema { name: "axis_attached", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "axis_removed", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "axis_range_changed", payload: Some(K::String), shape: Some(S::Mixed) },
];

pub(crate) const PLOT_LEGEND_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("interactive", PropertyValueKind::Bool, true, true),
    PropertySchema::new("draggable", PropertyValueKind::Bool, true, true),
    PropertySchema::new("position", PropertyValueKind::String, true, true),
    PropertySchema::new("entry_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

pub(crate) const EV_PLOT_LEGEND: &[EventSchema] =
    &[EventSchema { name: "entry_toggled", payload: Some(K::UInt), shape: Some(S::Scalar) }];

#[cfg(feature = "figure")]
pub(crate) const SCALE_WIDGET_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("title", PropertyValueKind::String, true, true),
    PropertySchema::new("side", PropertyValueKind::String, true, true),
    PropertySchema::new("minimum", PropertyValueKind::Float, true, true),
    PropertySchema::new("maximum", PropertyValueKind::Float, true, true),
    PropertySchema::new("tick_count", PropertyValueKind::UInt, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

#[cfg(feature = "figure")]
pub(crate) const EV_SCALE_WIDGET: &[EventSchema] = &[];

#[cfg(feature = "figure")]
pub(crate) const SCALE_DISPLAY_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("title", PropertyValueKind::String, true, false),
    PropertySchema::new("side", PropertyValueKind::String, true, false),
    PropertySchema::new("minimum", PropertyValueKind::Float, true, false),
    PropertySchema::new("maximum", PropertyValueKind::Float, true, false),
    PropertySchema::new("tick_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("read_only", PropertyValueKind::Bool, true, false),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

#[cfg(feature = "figure")]
pub(crate) const EV_SCALE_DISPLAY: &[EventSchema] = &[];

#[cfg(feature = "spatial3d")]
pub(crate) const EV_CHART3D: &[EventSchema] = &[
    EventSchema { name: "frame_changed", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "point_picked", payload: Some(K::UInt), shape: Some(S::OptionalScalar) },
];

#[cfg(feature = "spatial3d")]
pub(crate) const CHART3D_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("title", PropertyValueKind::String, true, true),
    PropertySchema::new("item_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("frame_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("controller_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("toolbar_visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];
