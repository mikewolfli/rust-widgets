// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Plotting and chart suite for `rust_widgets`.
//!
//! # Layering
//!
//! The crate groups the plotting capability into independent layers:
//!
//! * [`base`] — pure data and geometry primitives (intervals, samples, clipping,
//!   colour maps, scales, series, rasters, splines and fitters).
//! * [`engine`] — the drawing engine and the composable plot item protocol.
//! * [`items`] — 2D plot items built on the engine.
//! * [`widget`] — the control layer: migrated chart controls and plot containers.
//!
//! Optional families are gated by their features: [`interact`], [`polar`], [`meter`],
//! [`figure`] and [`spatial3d`].
//!
//! # Installation
//!
//! ```text
//! rust_widgets::widget::register_shared_extension(rust_widgets_plots::install)
//!     .expect("register before the shared factory is built");
//! ```

extern crate alloc;

pub mod base;

#[cfg(feature = "charts")]
pub mod engine;

#[cfg(all(feature = "charts", device_profile))]
pub mod widget;

#[cfg(all(feature = "charts", device_profile))]
pub mod binding;

#[cfg(all(feature = "charts", device_profile))]
pub mod meter;

#[cfg(all(feature = "charts", device_profile))]
pub mod companions;

#[cfg(feature = "charts")]
pub mod items;

#[cfg(feature = "interact")]
pub mod interact;

#[cfg(feature = "polar")]
pub mod polar;

#[cfg(feature = "figure")]
pub mod figure;

#[cfg(feature = "spatial3d")]
pub mod spatial3d;

#[cfg(all(feature = "charts", device_profile))]
pub mod capability;

#[cfg(all(feature = "charts", device_profile))]
pub mod sample;

#[cfg(all(feature = "charts", device_profile))]
pub use capability::install;

/// Installs the plot controls and capabilities into a widget factory.
///
/// Builds without the chart controls or a device profile have nothing to register.
#[cfg(not(all(feature = "charts", device_profile)))]
pub fn install(
    _factory: &mut rust_widgets::widget::capability::WidgetFactory,
) -> Result<(), rust_widgets::widget::capability::types::RegistrationError> {
    Ok(())
}
