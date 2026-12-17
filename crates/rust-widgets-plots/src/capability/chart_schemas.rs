// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Capability schemas migrated from the parent crate for the chart controls.

use rust_widgets::widget::capability::{
    EventPayloadShape as S, EventSchema, PropertySchema, PropertyValueKind, PropertyValueKind as K,
};

// `ChartWidget`'s property contract. This is the single definition of the
// constant; it was previously written out twice in this file, which stayed
// invisible only while both copies were byte-identical.
pub(crate) const CHART_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::enumerated(
        "chart_type",
        true,
        true,
        &[
            "bar",
            "line",
            "area",
            "pie",
            "scatter",
            "waterfall",
            "funnel",
            "candlestick",
            "box_plot",
        ],
    ),
    // RW-67: the primary series' values. `set_series` remains the only way to supply more
    // than one series, because this carrier has one row and no series identity.
    PropertySchema::new("data", PropertyValueKind::NumberList, true, true),
    PropertySchema::new("point_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("label_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("series_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("labels", PropertyValueKind::StringList, true, true),
    PropertySchema::new("series_names", PropertyValueKind::StringList, true, true),
    PropertySchema::new("show_legend", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_tooltip", PropertyValueKind::Bool, true, true),
    PropertySchema::new("legend_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("tooltip_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("data_table_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("zoom_strip_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("axis_picker_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("binding_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

pub(crate) const RADAR_CHART_PROPERTIES: &[PropertySchema] = &[
    // RW-71: the axes and the sample matrix have carriers. `series` flattens the series
    // row by row, using `axes.len()` values per series; the flattening is documented on
    // the property implementation because a matrix has no nested-list carrier.
    PropertySchema::new("axes", PropertyValueKind::StringList, true, true),
    PropertySchema::new("series", PropertyValueKind::NumberList, true, true),
    // The axes and series are lists, written through `set_axes` /
    // `set_series`; the counts are what the property layer reports.
    PropertySchema::new("axis_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("series_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("show_grid", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_axis_labels", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_legend", PropertyValueKind::Bool, true, true),
    PropertySchema::new("hovered_axis", PropertyValueKind::UInt, true, false),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
    PropertySchema::new("series_names", PropertyValueKind::StringList, true, true),
];

pub(crate) const HEATMAP_PROPERTIES: &[PropertySchema] = &[
    // RW-70: the matrix as one row-major numeric list, and the two label lists. The
    // property API has no nested list, so `values` is flattened row by row (an empty cell
    // reads as `0.0`; writing `0.0` therefore stores a real zero, which is the documented
    // fidelity limit). `row_labels` and `column_labels` name the axes.
    PropertySchema::new("values", PropertyValueKind::NumberList, true, true),
    PropertySchema::new("row_labels", PropertyValueKind::StringList, true, true),
    PropertySchema::new("column_labels", PropertyValueKind::StringList, true, true),
    // The labels and the matrix are written through `set_data`; what the property
    // layer reports is the shape of what was set, plus the scale the colours
    // actually use. Reporting the *resolved* scale is what makes a derived range
    // inspectable — a caller otherwise cannot tell which values the published
    // `scale_minimum` / `scale_maximum` pair is standing in for.
    PropertySchema::new("row_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("column_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("scale_minimum", PropertyValueKind::Float, true, true),
    PropertySchema::new("scale_maximum", PropertyValueKind::Float, true, true),
    PropertySchema::new("resolved_minimum", PropertyValueKind::Float, true, false),
    PropertySchema::new("resolved_maximum", PropertyValueKind::Float, true, false),
    PropertySchema::new("show_labels", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_legend", PropertyValueKind::Bool, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
    PropertySchema::new("viewport_rows", PropertyValueKind::UInt, true, true),
    PropertySchema::new("viewport_columns", PropertyValueKind::UInt, true, true),
];

pub(crate) const MINI_CHART_PROPERTIES: &[PropertySchema] = &[
    // The series as records (BLUE26 B26.09) and the two axis bounds as scalars: `set_data`
    // and `set_range` take arguments the property API cannot carry, so the values
    // themselves are the properties.
    PropertySchema::records("data", true, true, &crate::items::mini_chart::MINI_CHART_DATA_SCHEMA),
    PropertySchema::new("min_value", PropertyValueKind::UInt, true, true),
    PropertySchema::new("max_value", PropertyValueKind::UInt, true, true),
    // `MiniChart` supports a strict subset of `Chart`'s types: its own `set`
    // arm accepts only `line` and `bar`, so publishing `pie`/`scatter` here
    // would advertise values the control refuses.
    PropertySchema::enumerated("chart_type", true, true, &["line", "bar"]),
    // The hover switch, published like the other Bool switches: the getter
    // reports the switch and the setter mirrors `set_hover_enabled`, which
    // also clears any marker the previous state left behind.
    PropertySchema::new("hover_enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

pub(crate) const LINE_CHART_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("title", PropertyValueKind::String, true, true),
    PropertySchema::new("x_axis_label", PropertyValueKind::String, true, true),
    PropertySchema::new("y_axis_label", PropertyValueKind::String, true, true),
    PropertySchema::new("show_grid", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_labels", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_legend", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_tooltip", PropertyValueKind::Bool, true, true),
    PropertySchema::new("zoom_enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("fill_area", PropertyValueKind::Bool, true, true),
    PropertySchema::new("line_color", PropertyValueKind::Color, true, true),
    PropertySchema::new("fill_color", PropertyValueKind::Color, true, true),
    PropertySchema::new("series_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("data_table_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("zoom_strip_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("axis_picker_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("tooltip_attached", PropertyValueKind::Bool, true, false),
    // RW-67: the primary series' points, flattened as `[x0, y0, x1, y1, ...]` because the
    // property API has no pair-list carrier. Multi-series data is not expressible here;
    // `LineChart::set_series` remains the Rust-only route for it.
    PropertySchema::new("data", PropertyValueKind::NumberList, true, true),
    PropertySchema::new("stroke_width", PropertyValueKind::Float, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

pub(crate) const SPARKLINE_PROPERTIES: &[PropertySchema] = &[
    // The sample series is a property as well as a command, so a document can spell it and
    // a designer can read it back. Order is the value, so it is a `NumberList` rather
    // than `Records`.
    PropertySchema::new("data", PropertyValueKind::NumberList, true, true),
    PropertySchema::new("stroke_width", PropertyValueKind::Float, true, true),
    PropertySchema::new("show_end_value", PropertyValueKind::Bool, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
    PropertySchema::new("fill", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_points", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_last_marker", PropertyValueKind::Bool, true, true),
    PropertySchema::new("capacity", PropertyValueKind::UInt, true, true),
];

pub(crate) const BAR_CHART_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("title", PropertyValueKind::String, true, true),
    PropertySchema::new("x_axis_label", PropertyValueKind::String, true, true),
    PropertySchema::new("y_axis_label", PropertyValueKind::String, true, true),
    PropertySchema::new("show_grid", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_values", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_legend", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_tooltip", PropertyValueKind::Bool, true, true),
    PropertySchema::new("zoom_enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("bar_color", PropertyValueKind::Color, true, true),
    PropertySchema::new("series_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("data_table_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("zoom_strip_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("axis_picker_attached", PropertyValueKind::Bool, true, false),
    PropertySchema::new("tooltip_attached", PropertyValueKind::Bool, true, false),
    // RW-67: the single-series bar values. Category labels are not part of this carrier;
    // a write preserves existing labels by position and leaves new positions unlabelled.
    // Multi-series data is `BarChart::set_series`, which needs its own labels vector and
    // therefore cannot be reconstructed from this property.
    PropertySchema::new("data", PropertyValueKind::NumberList, true, true),
    PropertySchema::new("bar_spacing", PropertyValueKind::Float, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

pub(crate) const PIE_CHART_PROPERTIES: &[PropertySchema] = &[
    // RW-67: the slice values and labels as two parallel lists. Colours, the exploded flag
    // and the visible flag are preserved by position when these are written; new positions
    // take the chart's default colour. A shorter `labels` list leaves the remaining slices
    // unlabelled rather than shifting the labels that were supplied.
    PropertySchema::new("values", PropertyValueKind::NumberList, true, true),
    PropertySchema::new("labels", PropertyValueKind::StringList, true, true),
    PropertySchema::new("donut", PropertyValueKind::Bool, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

/// Crosshair overlay for a chart (RW-77).
///
/// Registered under `WidgetKind::ChartTooltip` because the enum has no crosshair kind;
/// the canonical name and this table are what distinguish it from the tooltip bubble.
pub(crate) const CHART_CROSSHAIR_PROPERTIES: &[PropertySchema] = &[
    // Two signed numbers, `[x, y]`; `Null` when hidden.
    PropertySchema::new("position", PropertyValueKind::NumberList, true, true),
    // CH2-05: readable only. A crosshair has no series data of its own, so "snap" is a
    // host-side decision the control cannot perform; publishing it as writable claimed an
    // effect nothing implemented.
    PropertySchema::new("snap_to_data_point", PropertyValueKind::Bool, true, false),
    PropertySchema::new("show_x", PropertyValueKind::Bool, true, true),
    PropertySchema::new("show_y", PropertyValueKind::Bool, true, true),
    PropertySchema::new("follow_pointer", PropertyValueKind::Bool, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

/// Chart reference line (COMP-A1). `line_count` is a read-only summary of the
/// annotations the host attached; the rest are the line's own paint switches.
pub(crate) const CHART_REFERENCE_LINE_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("line_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("label_visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("hit_target", PropertyValueKind::UInt, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

/// Per-series axis assignment for a chart (`COMP-26`).
///
/// `assignments` is one edge token per series in `series_names` order, and each `edges`
/// entry is the `[edge, label, auto_range]` triple the reader produces.
pub(crate) const AXIS_PICKER_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("series_names", PropertyValueKind::StringList, true, true),
    PropertySchema::new("assignments", PropertyValueKind::StringList, true, true),
    PropertySchema::new("edges", PropertyValueKind::StringList, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

pub(crate) const EV_LINE_CHART: &[EventSchema] = &[
    EventSchema { name: "data_changed", payload: None, shape: None },
    EventSchema { name: "point_clicked", payload: Some(K::UInt), shape: Some(S::Tuple2) },
    EventSchema { name: "point_hovered", payload: Some(K::UInt), shape: Some(S::Tuple2) },
    EventSchema { name: "point_unhovered", payload: Some(K::UInt), shape: Some(S::Tuple2) },
    EventSchema { name: "series_toggled", payload: Some(K::String), shape: Some(S::Mixed) },
];

pub(crate) const EV_BAR_CHART: &[EventSchema] = &[
    EventSchema { name: "bar_clicked", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "bar_clicked_with_series", payload: Some(K::UInt), shape: Some(S::Tuple2) },
    EventSchema { name: "bar_hovered", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "bar_hovered_with_series", payload: Some(K::UInt), shape: Some(S::Tuple2) },
    EventSchema { name: "bar_unhovered", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema {
        name: "bar_unhovered_with_series",
        payload: Some(K::UInt),
        shape: Some(S::Tuple2),
    },
    EventSchema { name: "data_changed", payload: None, shape: None },
    EventSchema { name: "series_toggled", payload: Some(K::String), shape: Some(S::Mixed) },
];

pub(crate) const EV_PIE_CHART: &[EventSchema] = &[
    EventSchema { name: "data_changed", payload: None, shape: None },
    EventSchema { name: "series_toggled", payload: Some(K::String), shape: Some(S::Mixed) },
    EventSchema { name: "slice_clicked", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "slice_hovered", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "slice_unhovered", payload: Some(K::UInt), shape: Some(S::Scalar) },
];

pub(crate) const EV_RADAR_CHART: &[EventSchema] = &[
    EventSchema { name: "axis_hovered", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "axis_unhovered", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "series_clicked", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema {
        name: "series_visibility_changed",
        payload: Some(K::String),
        shape: Some(S::Mixed),
    },
    EventSchema { name: "vertex_clicked", payload: Some(K::UInt), shape: Some(S::Tuple2) },
    EventSchema { name: "vertex_hovered", payload: Some(K::UInt), shape: Some(S::Tuple2) },
    EventSchema { name: "vertex_unhovered", payload: Some(K::UInt), shape: Some(S::Tuple2) },
];

pub(crate) const EV_HEATMAP: &[EventSchema] = &[
    EventSchema { name: "cell_clicked", payload: Some(K::UInt), shape: Some(S::Tuple2) },
    EventSchema { name: "cell_double_clicked", payload: Some(K::UInt), shape: Some(S::Tuple2) },
    EventSchema { name: "cell_hovered", payload: Some(K::UInt), shape: Some(S::Tuple2) },
    EventSchema { name: "cell_unhovered", payload: Some(K::UInt), shape: Some(S::Tuple2) },
    EventSchema { name: "region_selected", payload: Some(K::UInt), shape: Some(S::Tuple4) },
];

pub(crate) const EV_SPARKLINE: &[EventSchema] = &[
    EventSchema { name: "last_value_clicked", payload: Some(K::Float), shape: Some(S::Scalar) },
    EventSchema { name: "value_hovered", payload: Some(K::String), shape: Some(S::Mixed) },
    EventSchema { name: "value_unhovered", payload: Some(K::String), shape: Some(S::Mixed) },
];

pub(crate) const EV_MINI_CHART: &[EventSchema] = &[EventSchema {
    name: "point_hover_changed",
    payload: Some(K::UInt),
    shape: Some(S::OptionalScalar),
}];

pub(crate) const EV_CHART: &[EventSchema] = &[
    EventSchema { name: "data_changed", payload: None, shape: None },
    EventSchema { name: "data_point_clicked", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "data_point_hovered", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "data_point_unhovered", payload: Some(K::UInt), shape: Some(S::Scalar) },
    EventSchema { name: "series_toggled", payload: Some(K::String), shape: Some(S::Mixed) },
    EventSchema { name: "viewport_changed", payload: Some(K::UInt), shape: Some(S::Tuple2) },
    EventSchema { name: "zoom_changed", payload: Some(K::Float), shape: Some(S::OptionalTuple2) },
    EventSchema { name: "zoom_y_changed", payload: Some(K::Float), shape: Some(S::OptionalTuple2) },
];

pub(crate) const EV_AXIS_PICKER: &[EventSchema] =
    &[EventSchema { name: "axis_assigned", payload: Some(K::String), shape: Some(S::Mixed) }];

pub(crate) const EV_CHART_CROSSHAIR: &[EventSchema] = &[
    EventSchema {
        name: "crosshair_moved",
        payload: Some(K::Float),
        shape: Some(S::OptionalTuple2),
    },
    EventSchema { name: "position_changed", payload: Some(K::String), shape: Some(S::Scalar) },
];

pub(crate) const EV_CHART_REFERENCE_LINE: &[EventSchema] =
    &[EventSchema { name: "line_crossed", payload: Some(K::String), shape: Some(S::Mixed) }];
