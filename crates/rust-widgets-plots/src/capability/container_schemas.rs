// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Capability schemas for the plot container controls.

use rust_widgets::widget::capability::{PropertySchema, PropertyValueKind};

macro_rules! container_properties {
    ($name:ident, $count:literal) => {
        pub(crate) const $name: &[PropertySchema] = &[
            PropertySchema::new("title", PropertyValueKind::String, true, true),
            PropertySchema::new($count, PropertyValueKind::UInt, true, false),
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

#[cfg(feature = "spatial3d")]
pub(crate) const CHART3D_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("item_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("frame_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];
