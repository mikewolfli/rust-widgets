// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Capability schemas for the plot container controls and plain parts.

use rust_widgets::widget::capability::{
    EventPayloadShape as S, EventSchema, PropertySchema, PropertyValueKind, PropertyValueKind as K,
};

macro_rules! container_properties {
    ($name:ident, $count:literal $(, $extra:literal)*) => {
        pub(crate) const $name: &[PropertySchema] = &[
            PropertySchema::new("title", PropertyValueKind::String, true, true),
            PropertySchema::new($count, PropertyValueKind::UInt, true, false),
            $(
                PropertySchema::new($extra, PropertyValueKind::UInt, true, false),
            )*
            PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
            PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
            PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
            PropertySchema::new("geometry", PropertyValueKind::String, false, false),
        ];
    };
}

container_properties!(PLOT2D_PROPERTIES, "item_count");
#[cfg(feature = "polar")]
container_properties!(POLAR_CHART_PROPERTIES, "item_count");
#[cfg(feature = "figure")]
container_properties!(PLOT_FIGURE_PROPERTIES, "chart_count");
#[cfg(feature = "figure")]
container_properties!(PARASITE_PLOT_PROPERTIES, "axis_count");

pub(crate) const EV_PLOT2D: &[EventSchema] = &[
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
container_properties!(CHART3D_PROPERTIES, "item_count", "frame_count");
