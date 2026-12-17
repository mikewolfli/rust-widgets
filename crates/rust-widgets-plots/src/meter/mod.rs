// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Meter and gauge family (feature `meter`).
//!
//! The migrated [`dial::Dial`] and [`gauge::Gauge`] controls live beside the new meter
//! controls. Control names avoid the parent crate's existing `Slider`, `Clock`, `Compass`,
//! `Meter` and `Gauge` kinds except for the migrated `Dial` and `Gauge`, which keep their
//! names (plan §1.2/§1.4).
//!
//! [`slider_protocol`] states the shared range/step/invert/tick rules once; the slider-like
//! controls ([`ScaleSlider`], [`RotaryWheel`], [`Knob`]) all implement it.

pub mod dial;
pub mod gauge;

#[cfg(feature = "meter")]
pub mod compass_rose;
#[cfg(feature = "meter")]
pub mod counter;
#[cfg(feature = "meter")]
pub mod dial_needle;
#[cfg(feature = "meter")]
pub mod knob;
#[cfg(feature = "meter")]
pub mod range_gauge;
#[cfg(feature = "meter")]
pub mod rotary_wheel;
#[cfg(feature = "meter")]
pub mod scale_slider;
// Shared by the always-present migrated Dial/Gauge as well as the optional
// meter controls, so the module itself is not gated on `meter`.
pub mod slider_protocol;
#[cfg(feature = "meter")]
pub mod thermometer;

pub use dial::Dial;
pub use gauge::{Gauge, GaugeNeedleStyle, GaugeZone, ValueBand};

#[cfg(feature = "meter")]
pub use compass_rose::{CompassRose, RoseStyle};
#[cfg(feature = "meter")]
pub use counter::Counter;
#[cfg(feature = "meter")]
pub use dial_needle::{DialNeedle, NeedleStyle};
#[cfg(feature = "meter")]
pub use knob::{Knob, KnobMarkerStyle};
#[cfg(feature = "meter")]
pub use range_gauge::RangeGauge;
#[cfg(feature = "meter")]
pub use rotary_wheel::RotaryWheel;
#[cfg(feature = "meter")]
pub use scale_slider::ScaleSlider;
#[cfg(feature = "meter")]
pub use slider_protocol::{SliderProtocol, SliderRange, TickSpec};
#[cfg(feature = "meter")]
pub use thermometer::Thermometer;
