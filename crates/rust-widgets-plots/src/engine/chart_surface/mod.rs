// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Chart surface family: the general-purpose chart control and its two overlays.
//!
//! This folder groups the whole family so its members are identifiable at a glance:
//!
//! * [`chart`] — the main `ChartWidget` control: series model, runtime-switchable
//!   `ChartType`, axes, legend and hover/click hit-testing.
//! * [`chart_crosshair`] — the `ChartCrosshair` companion painted at the hover position.
//! * [`chart_reference_line`] — the `ChartReferenceLine` companion drawing fixed value lines.
//!
//! # Layering
//!
//! These files are **control layer** code. The drawing engine they share lives in
//! [`crate::engine`].

pub mod chart;
pub mod chart_crosshair;
pub mod chart_reference_line;

pub use chart::ChartType;
pub use chart::ChartWidget;
pub use chart_crosshair::{ChartCrosshair, CrosshairMode};
pub use chart_reference_line::{ChartReferenceLine, ReferenceAxis, ReferenceLineSpec};
