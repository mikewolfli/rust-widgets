// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Capability schemas for the meter family.

use rust_widgets::widget::capability::{
    EventPayloadShape as S, EventSchema, PropertySchema, PropertyValueKind, PropertyValueKind as K,
};

pub(crate) const GAUGE_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("value", PropertyValueKind::Float, true, true),
    PropertySchema::new("minimum", PropertyValueKind::Float, true, true),
    PropertySchema::new("maximum", PropertyValueKind::Float, true, true),
    PropertySchema::new("label", PropertyValueKind::String, true, true),
    PropertySchema::new("unit", PropertyValueKind::String, true, true),
    PropertySchema::new("zone_count", PropertyValueKind::UInt, true, false),
    PropertySchema::new("animated", PropertyValueKind::Bool, true, true),
    PropertySchema::new("thickness", PropertyValueKind::UInt, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
    PropertySchema::new("bands", PropertyValueKind::StringList, true, true),
    PropertySchema::new("tick_count", PropertyValueKind::UInt, true, true),
    PropertySchema::new("start_angle", PropertyValueKind::Float, true, true),
    PropertySchema::new("end_angle", PropertyValueKind::Float, true, true),
    PropertySchema::enumerated("needle_style", true, true, &["none", "line", "triangle"]),
    PropertySchema::new("unit_label", PropertyValueKind::String, true, true),
];

pub(crate) const DIAL_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("minimum", PropertyValueKind::Int, true, true),
    PropertySchema::new("maximum", PropertyValueKind::Int, true, true),
    PropertySchema::new("value", PropertyValueKind::Int, true, true),
    PropertySchema::new("single_step", PropertyValueKind::Int, true, true),
    PropertySchema::new("page_step", PropertyValueKind::Int, true, true),
    PropertySchema::new("notches_visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("notch_target", PropertyValueKind::Float, true, true),
    PropertySchema::new("wrapping", PropertyValueKind::Bool, true, true),
    PropertySchema::new("origin", PropertyValueKind::Float, true, true),
    PropertySchema::new("scale_start", PropertyValueKind::Float, true, true),
    PropertySchema::new("scale_end", PropertyValueKind::Float, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

#[cfg(feature = "meter")]
pub(crate) const RANGE_GAUGE_PROPERTIES: &[PropertySchema] = GAUGE_PROPERTIES;

#[cfg(feature = "meter")]
pub(crate) const EV_RANGE_GAUGE: &[EventSchema] = EV_GAUGE;

#[cfg(feature = "meter")]
pub(crate) const COMPASS_ROSE_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("heading", PropertyValueKind::Float, true, true),
    PropertySchema::enumerated("style", true, true, &["circle", "fan"]),
    PropertySchema::new("rays", PropertyValueKind::UInt, true, true),
    PropertySchema::new("size_ratio", PropertyValueKind::Float, true, true),
    PropertySchema::new("step", PropertyValueKind::Float, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

#[cfg(feature = "meter")]
pub(crate) const EV_COMPASS_ROSE: &[EventSchema] =
    &[EventSchema { name: "heading_changed", payload: Some(K::Float), shape: Some(S::Scalar) }];

#[cfg(feature = "meter")]
pub(crate) const DIAL_NEEDLE_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::enumerated("style", true, true, &["simple", "rotating", "metallic"]),
    PropertySchema::new("fraction", PropertyValueKind::Float, true, true),
    PropertySchema::new("step", PropertyValueKind::Float, true, true),
    PropertySchema::new("length", PropertyValueKind::Float, true, true),
    PropertySchema::new("width", PropertyValueKind::UInt, true, true),
    PropertySchema::new("hub_radius", PropertyValueKind::UInt, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

#[cfg(feature = "meter")]
pub(crate) const EV_DIAL_NEEDLE: &[EventSchema] =
    &[EventSchema { name: "fraction_changed", payload: Some(K::Float), shape: Some(S::Scalar) }];

pub(crate) const EV_GAUGE: &[EventSchema] = &[
    EventSchema { name: "band_clicked", payload: Some(K::String), shape: Some(S::Scalar) },
    EventSchema { name: "value_changed", payload: Some(K::Float), shape: Some(S::Scalar) },
];

pub(crate) const EV_DIAL: &[EventSchema] = &[
    EventSchema { name: "slider_pressed", payload: None, shape: None },
    EventSchema { name: "slider_released", payload: None, shape: None },
    EventSchema { name: "value_changed", payload: Some(K::Int), shape: Some(S::Scalar) },
];

#[cfg(feature = "meter")]
pub(crate) const SCALE_SLIDER_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("minimum", PropertyValueKind::Float, true, true),
    PropertySchema::new("maximum", PropertyValueKind::Float, true, true),
    PropertySchema::new("value", PropertyValueKind::Float, true, true),
    PropertySchema::new("step", PropertyValueKind::Float, true, true),
    PropertySchema::new("inverted", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tick_spacing", PropertyValueKind::Float, true, true),
    PropertySchema::new("minor_per_major", PropertyValueKind::UInt, true, true),
    PropertySchema::new("show_minor", PropertyValueKind::Bool, true, true),
    PropertySchema::new("orientation", PropertyValueKind::String, true, true),
    PropertySchema::new("groove", PropertyValueKind::Bool, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

#[cfg(feature = "meter")]
pub(crate) const ROTARY_WHEEL_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("minimum", PropertyValueKind::Float, true, true),
    PropertySchema::new("maximum", PropertyValueKind::Float, true, true),
    PropertySchema::new("value", PropertyValueKind::Float, true, true),
    PropertySchema::new("step", PropertyValueKind::Float, true, true),
    PropertySchema::new("wrapping", PropertyValueKind::Bool, true, true),
    PropertySchema::new("total_angle", PropertyValueKind::Float, true, true),
    PropertySchema::new("mass", PropertyValueKind::Float, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

#[cfg(feature = "meter")]
pub(crate) const KNOB_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("minimum", PropertyValueKind::Float, true, true),
    PropertySchema::new("maximum", PropertyValueKind::Float, true, true),
    PropertySchema::new("value", PropertyValueKind::Float, true, true),
    PropertySchema::new("step", PropertyValueKind::Float, true, true),
    PropertySchema::new("inverted", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tick_spacing", PropertyValueKind::Float, true, true),
    PropertySchema::new("minor_per_major", PropertyValueKind::UInt, true, true),
    PropertySchema::new("ticks_visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("total_angle", PropertyValueKind::Float, true, true),
    PropertySchema::enumerated("marker_style", true, true, &["tick", "triangle", "dot", "nub"]),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

#[cfg(feature = "meter")]
pub(crate) const COUNTER_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("value", PropertyValueKind::Int, true, true),
    PropertySchema::new("minimum", PropertyValueKind::Int, true, true),
    PropertySchema::new("maximum", PropertyValueKind::Int, true, true),
    PropertySchema::new("step", PropertyValueKind::Int, true, true),
    PropertySchema::new("label", PropertyValueKind::String, true, true),
    PropertySchema::new("decrement_step", PropertyValueKind::UInt, true, true),
    PropertySchema::new("increment_step", PropertyValueKind::UInt, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

#[cfg(feature = "meter")]
pub(crate) const THERMOMETER_PROPERTIES: &[PropertySchema] = &[
    PropertySchema::new("value", PropertyValueKind::Float, true, true),
    PropertySchema::new("minimum", PropertyValueKind::Float, true, true),
    PropertySchema::new("maximum", PropertyValueKind::Float, true, true),
    PropertySchema::new("warning_level", PropertyValueKind::Float, true, true),
    PropertySchema::new("unit", PropertyValueKind::String, true, true),
    PropertySchema::new("tick_count", PropertyValueKind::UInt, true, true),
    PropertySchema::new("pipe_width", PropertyValueKind::UInt, true, true),
    PropertySchema::new("border_width", PropertyValueKind::UInt, true, true),
    PropertySchema::new("alarm_color", PropertyValueKind::Color, true, true),
    PropertySchema::new("enabled", PropertyValueKind::Bool, true, true),
    PropertySchema::new("visible", PropertyValueKind::Bool, true, true),
    PropertySchema::new("tooltip", PropertyValueKind::String, true, true),
    PropertySchema::new("geometry", PropertyValueKind::String, false, false),
];

#[cfg(feature = "meter")]
pub(crate) const EV_SCALE_SLIDER: &[EventSchema] = &[
    EventSchema { name: "value_changed", payload: Some(K::Float), shape: Some(S::Scalar) },
    EventSchema::unit("slider_pressed"),
    EventSchema::unit("slider_released"),
];

#[cfg(feature = "meter")]
pub(crate) const EV_ROTARY_WHEEL: &[EventSchema] = &[
    EventSchema { name: "value_changed", payload: Some(K::Float), shape: Some(S::Scalar) },
    EventSchema::unit("wheel_pressed"),
    EventSchema::unit("wheel_released"),
];

#[cfg(feature = "meter")]
pub(crate) const EV_KNOB: &[EventSchema] = &[
    EventSchema { name: "value_changed", payload: Some(K::Float), shape: Some(S::Scalar) },
    EventSchema::unit("knob_pressed"),
    EventSchema::unit("knob_released"),
];

#[cfg(feature = "meter")]
pub(crate) const EV_COUNTER: &[EventSchema] =
    &[EventSchema { name: "value_changed", payload: Some(K::Int), shape: Some(S::Scalar) }];

#[cfg(feature = "meter")]
pub(crate) const EV_THERMOMETER: &[EventSchema] =
    &[EventSchema { name: "value_changed", payload: Some(K::Float), shape: Some(S::Scalar) }];
