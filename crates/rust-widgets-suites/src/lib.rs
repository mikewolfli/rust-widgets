// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Optional widget suites for `rust_widgets`.
//!
//! # What this package is
//!
//! The parent crate is deliberately one layer: the widget primitives, the layout engines, the
//! runtime and the platform backends. Controls that are useful but not universal live here in
//! **suites** — groups of controls that solve one job together.
//!
//! The first group is [`form_widgets`]: [`Form`] collects labelled fields and
//! validates them, and [`FormSet`] pages several forms with one active page
//! and aggregate validity. The [`webview`] group carries the browser model and its controls; the
//! other groups are enabled through their Cargo features.
//!
//! # Installing
//!
//! The dependency runs one way — this package depends on `rust_widgets`, never the reverse — so a
//! host installs the group into the **shared** factory, before the first control is created:
//!
//! ```text
//! // At startup, before anything builds a control or parses a document:
//! rust_widgets::widget::register_shared_extension(rust_widgets_suites::install)
//!     .expect("the shared table was not built yet");
//!
//! // From here on the shared table can build this package's controls by name. That is the same
//! // table `create_widget_of_kind`, the JSON loader and the designer catalogue read, so a
//! // document can drop a `form` next to a core control with no extra wiring.
//! let form = rust_widgets::widget::WidgetFactory::shared()
//!     .create("form", Rect::new(0, 0, 360, 320), "Account")
//!     .expect("the suite registered `form`");
//! ```
//!
//! `register_shared_extension` freezes the list on the first `WidgetFactory::shared()` call; a
//! registration after that returns `SharedFactoryError::AlreadyBuilt` rather than succeeding into
//! a list nothing will read. An extension that collides with an existing name leaves that control
//! out and is reported by `shared_extension_failures()`.
//!
//! A host that wants its own table instead of the shared one can build it directly — the result is
//! the same table with the same controls, just not the one the rest of the library reads:
//!
//! ```text
//! let factory = rust_widgets::widget::WidgetFactory::new_with_extensions(&[install])?;
//! ```
//!
//! `install` returns the first `RegistrationError` instead of shadowing a name the parent (or an
//! earlier install) already owns.
//!
//! # Adding a suite later
//!
//! Each group is a module with its own `capability` submodule and an `install` function; the crate
//! root's [`install`] calls them in turn. A group owns its names, schemas and constructors, so
//! adding one never edits another.
//!
//! # Profiles
//!
//! The suite targets a device profile (`desktop`/`tablet`/`mobile`), the same set the parent's full
//! widget layer targets. It is not part of the `mini`/`embedded` stripped builds: those have no
//! widget registry to mount a form's fields into.

// The migrated groups use `alloc` directly (`alloc::format!`, `alloc::vec!`), which a `std` crate
// does not put in the extern prelude.
extern crate alloc;

#[cfg(feature = "form")]
pub mod form_widgets;

#[cfg(feature = "webview")]
pub mod webview;

#[cfg(feature = "finance")]
pub mod finance;

#[cfg(feature = "maps")]
pub mod maps;

#[cfg(feature = "project")]
pub mod project;

#[cfg(feature = "devtools")]
pub mod devtools;

#[cfg(feature = "media-playback")]
pub mod media_playback;

#[cfg(test)]
mod wiring_tests;

/// Verification-only sample-data fills for the controls this package registers.
pub mod sample;

/// Fades a disabled suite control toward its own surface.
///
/// The finance panes, the map companions and the terminal all guard their **events** on
/// `BaseWidget::is_enabled`, and their `draw` used to be pixel-identical in both states. A
/// disabled control must recede visually too, so this is the same surface-direction veil the core
/// `Label`/`Frame` use (`DISABLED_VEIL_ALPHA`): it lightens a dark surface and darkens a light one
/// instead of laying down a mid-grey with no direction (T3-11).
///
/// Call this **after** the control has painted its content, so the veil covers it.
///
/// The gate covers every content group with a `Draw` impl: the earlier three-feature list made
/// the helper unreachable from half the crate, so those controls could not call it at all
/// (W5-03). A `form`-only build compiles the helper with no caller today, so the dead-code lint
/// is allowed in exactly that configuration rather than everywhere.
#[cfg_attr(
    not(any(
        feature = "finance",
        feature = "maps",
        feature = "devtools",
        feature = "media-playback",
        feature = "webview",
        feature = "project"
    )),
    allow(dead_code)
)]
#[cfg(any(
    feature = "finance",
    feature = "maps",
    feature = "devtools",
    feature = "media-playback",
    feature = "webview",
    feature = "project",
    feature = "form"
))]
pub(crate) fn veil_if_disabled(
    base: &rust_widgets::widget::BaseWidget,
    context: &mut rust_widgets::render::RenderContext,
) {
    if base.is_enabled() {
        return;
    }
    let rect = base.geometry();
    let surface = base
        .style()
        .background_color
        .or_else(|| rust_widgets::style::palette_shared().map(|colors| colors.background));
    let veil = match surface {
        Some(surface) => {
            surface.with_alpha(rust_widgets::widget::metrics::dimensions::DISABLED_VEIL_ALPHA)
        }
        // No surface to fade toward: the historical grey is the honest fallback.
        None => rust_widgets::core::Color::rgba(128, 128, 128, 60),
    };
    context.fill_rect(rect, veil);
}

use rust_widgets::widget::capability::types::RegistrationError;
use rust_widgets::widget::capability::WidgetFactory;

#[cfg(feature = "form")]
pub use form_widgets::{
    create_form, create_form_set, default_property_value, form_capability, form_set_capability,
    published_event_names, published_property_names, Form, FormField, FormFieldLayout,
    FormLabelPosition, FormPage, FormSet, FormSetHeaderStyle,
};

#[cfg(feature = "webview")]
pub use webview::{
    create_web_find_bar, create_web_history_panel, create_web_view, web_find_bar_capability,
    web_history_panel_capability, web_view_capability, WebEngineView, WebFindBar, WebHistoryPanel,
    WebView,
};

#[cfg(feature = "finance")]
pub use finance::{
    candlestick_chart_capability, create_candlestick_chart, create_depth_chart,
    create_indicator_chart, create_order_book, create_quote_board, create_volume_chart,
    depth_chart_capability, indicator_chart_capability, order_book_capability,
    quote_board_capability, volume_chart_capability, CandlestickChart, DepthChart, IndicatorChart,
    OrderBookWidget, QuoteBoard, VolumeChart,
};

/// Installs the form group into `factory`.
///
/// The per-group entry point, so a host that wants one group can install exactly that one.
#[cfg(feature = "form")]
pub fn install_form_group(factory: &mut WidgetFactory) -> Result<(), RegistrationError> {
    form_widgets::install(factory)
}

/// Installs the web group into `factory`.
///
/// The per-group entry point, so a host that wants one group can install exactly that one.
#[cfg(feature = "webview")]
pub fn install_webview_group(factory: &mut WidgetFactory) -> Result<(), RegistrationError> {
    webview::install(factory)
}

/// Installs the finance group into `factory`.
///
/// The per-group entry point, so a host that wants one group can install exactly that one.
#[cfg(feature = "finance")]
pub fn install_finance_group(factory: &mut WidgetFactory) -> Result<(), RegistrationError> {
    finance::install(factory)
}

/// Installs the maps group into `factory`.
///
/// The per-group entry point, so a host that wants one group can install exactly that one.
#[cfg(feature = "maps")]
pub fn install_maps_group(factory: &mut WidgetFactory) -> Result<(), RegistrationError> {
    maps::install(factory)
}

/// Installs the project group into `factory`.
///
/// The per-group entry point, so a host that wants one group can install exactly that one.
#[cfg(feature = "project")]
pub fn install_project_group(factory: &mut WidgetFactory) -> Result<(), RegistrationError> {
    project::install(factory)
}

/// Installs the devtools group into `factory`.
///
/// The per-group entry point, so a host that wants one group can install exactly that one.
#[cfg(feature = "devtools")]
pub fn install_devtools_group(factory: &mut WidgetFactory) -> Result<(), RegistrationError> {
    devtools::install(factory)
}

/// Installs the media-playback group into `factory`.
///
/// The per-group entry point, so a host that wants one group can install exactly that one.
#[cfg(feature = "media-playback")]
pub fn install_media_playback_group(factory: &mut WidgetFactory) -> Result<(), RegistrationError> {
    media_playback::install(factory)
}

/// Installs every enabled suite group into `factory`.
///
/// The order is the registration order, and `try_register` makes a duplicate name an error rather
/// than a silent last-writer-wins. A group compiled out by its feature contributes no names.
pub fn install(factory: &mut WidgetFactory) -> Result<(), RegistrationError> {
    // With every suite feature off there is nothing to install; the reference still counts as
    // used so a no-feature build stays warning-free (the CI leg added for W8-04).
    let _ = &*factory;
    #[cfg(feature = "form")]
    install_form_group(factory)?;
    #[cfg(feature = "webview")]
    install_webview_group(factory)?;
    #[cfg(feature = "finance")]
    install_finance_group(factory)?;
    #[cfg(feature = "maps")]
    install_maps_group(factory)?;
    #[cfg(feature = "project")]
    install_project_group(factory)?;
    #[cfg(feature = "devtools")]
    install_devtools_group(factory)?;
    #[cfg(feature = "media-playback")]
    install_media_playback_group(factory)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `install` must be usable **directly** as a shared-factory extension.
    ///
    /// The example in this crate's docs passes `install` to
    /// `rust_widgets::widget::register_shared_extension`, so the two signatures are one contract:
    /// if either changes, this line stops compiling and the documented installation stops working
    /// at the same moment.
    #[test]
    fn install_has_the_shared_extension_signature() {
        let extension: rust_widgets::widget::SharedFactoryExtension = install;
        let _ = extension;
    }

    /// A second install of the same group reports the name it collided on.
    ///
    /// Kept separate from the signature check so a build that turns `form` off still verifies
    /// the signature the crate's own documentation relies on.
    #[cfg(feature = "form")]
    #[test]
    fn a_duplicate_extension_reports_the_name_it_collided_on() {
        let extension: rust_widgets::widget::SharedFactoryExtension = install;
        let group: rust_widgets::widget::SharedFactoryExtension = install_form_group;

        // Both must also be accepted by the constructor that applies a list, which is the
        // non-global path a host with its own table takes.
        let result = WidgetFactory::new_with_extensions(&[extension, group]);
        assert!(
            matches!(result, Err(RegistrationError::NameTaken { .. })),
            "the second install of `form` must report the name it collided on"
        );
    }
}
