// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Polar plot family (feature `polar`).
//!
//! # Layer distinction (principle #49)
//!
//! * **Item/model layer** (feature `polar`): [`chart`], [`curve`], [`fitter`], [`grid`],
//!   [`interaction`], [`item`], [`layout`] and [`spectrogram`] hold the resolution-independent
//!   polar chart model and drawable items.
//! * **Control layer** (`charts` + `device_profile` for [`pie_chart`] and [`radar_chart`];
//!   `polar` + `device_profile` for [`polar_chart`]): widgets own `WidgetKind`, events,
//!   signals and property contracts, and connect to the model layer only through its
//!   public contracts. `PieChart` and `RadarChart` stay available without the `polar`
//!   feature, matching their pre-migration gating.

#[cfg(feature = "polar")]
pub mod bar;
#[cfg(feature = "polar")]
pub mod chart;
#[cfg(feature = "polar")]
pub mod curve;
#[cfg(feature = "polar")]
pub mod fitter;
#[cfg(feature = "polar")]
pub mod grid;
#[cfg(feature = "polar")]
pub mod interaction;
#[cfg(feature = "polar")]
pub mod item;
#[cfg(feature = "polar")]
pub mod layout;
#[cfg(all(feature = "charts", device_profile))]
pub mod pie_chart;
#[cfg(all(feature = "polar", device_profile))]
pub mod polar_chart;
#[cfg(all(feature = "charts", device_profile))]
pub mod radar_chart;
#[cfg(feature = "polar")]
pub mod spectrogram;

#[cfg(feature = "polar")]
pub use bar::{PolarBar, PolarBarItem};
#[cfg(all(feature = "polar", not(device_profile)))]
pub use chart::PolarChart;
#[cfg(feature = "polar")]
pub use curve::{PolarCurve, PolarMarker, PolarMarkerShape};
#[cfg(feature = "polar")]
pub use fitter::PolarFitter;
#[cfg(feature = "polar")]
pub use grid::PolarGrid;
#[cfg(feature = "polar")]
pub use interaction::PolarPick;
#[cfg(feature = "polar")]
pub use item::PolarItem;
#[cfg(feature = "polar")]
pub use layout::PolarLayout;
#[cfg(all(feature = "charts", device_profile))]
pub use pie_chart::{PieChart, PieSlice};
#[cfg(all(feature = "polar", device_profile))]
pub use polar_chart::PolarChart;
#[cfg(all(feature = "charts", device_profile))]
pub use radar_chart::RadarChart;
#[cfg(feature = "polar")]
pub use spectrogram::PolarSpectrogram;
