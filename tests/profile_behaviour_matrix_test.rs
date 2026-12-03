// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S3-10: the full-profile half of the profile x behaviour matrix (F-08).
//!
//! # What this pins, and what the gate pins
//!
//! `docs/plans/profile_behaviour_matrix.md` registers, per `WidgetKind`, which profile classes
//! ship it and which name resolves it there. The doc is generated and compared by
//! `tools/check_profile_behaviour_matrix.py`, which can see the `cfg`s and the tables but cannot
//! build a registry. These tests are the other half: in the one profile that has the capability
//! registry, every registered control must actually be **constructible** and report the kind and
//! palette category its row declares. A row without a working constructor is the
//! "half-implemented" state the plan item forbids, and it is invisible to a source-only check.
//!
//! `#![cfg(full_widgets)]` because `WidgetFactory` exists only where a device profile installs
//! the core registrations.

#![cfg(full_widgets)]

use rust_widgets::core::Rect;
use rust_widgets::widget::capability::WidgetFactory;
use rust_widgets::widget::WidgetKind;

/// The palette vocabulary the matrix gate closes over.
const CATEGORIES: &[&str] = &[
    "advanced",
    "basic",
    "chart",
    "companion",
    "container",
    "cupertino",
    "dialog",
    "display",
    "external",
    "input",
    "layout",
    "media",
    "menu",
    "misc",
    "navigation",
    "overlay",
    "special",
    "view",
    "window",
];

#[test]
fn every_registered_capability_builds_a_widget_of_its_declared_kind() {
    let factory = WidgetFactory::new_with_defaults();
    let mut checked = 0usize;
    for capability in factory.capabilities() {
        let widget = factory
            .create(capability.canonical_name, Rect::new(0, 0, 120, 32), "matrix")
            .unwrap_or_else(|| {
                panic!(
                    "`{}` publishes a capability row but has no constructor, so it is \
                     half-implemented",
                    capability.canonical_name
                )
            });
        assert_eq!(
            widget.kind(),
            capability.kind,
            "`{}` builds a widget of a different kind than its row declares",
            capability.canonical_name
        );
        checked += 1;
    }
    assert!(
        checked > 200,
        "only {checked} capabilities were exercised, so this test is not covering the registry it \
         exists to audit"
    );
}

#[test]
fn every_registered_kind_sits_in_the_closed_palette_vocabulary() {
    let factory = WidgetFactory::new_with_defaults();
    let mut kinds = 0usize;
    for capability in factory.capabilities() {
        let category = capability.kind.designer_category();
        assert!(
            CATEGORIES.contains(&category),
            "`{}` is grouped under `{category}`, which is outside the palette vocabulary",
            capability.canonical_name
        );
        let widget = factory
            .create(capability.canonical_name, Rect::new(0, 0, 120, 32), "matrix")
            .expect("the constructor exists");
        assert_eq!(
            widget.kind().designer_category(),
            category,
            "`{}` and its built widget disagree about the palette section",
            capability.canonical_name
        );
        kinds += 1;
    }
    assert!(kinds > 200, "only {kinds} capabilities were exercised");
}

/// The four controls whose registered name differs from the variant's own spelling, plus the
/// representative unstripped-only controls the plan names. Each must exist here (the full
/// profile ships them) and resolve to the name the registry uses — which is also the name the
/// registry-less profile must answer with, per `canonical_name_for_kind`.
#[test]
fn the_unstripped_controls_resolve_to_the_name_their_row_registers() {
    let factory = WidgetFactory::new_with_defaults();
    let cases: &[(&str, WidgetKind)] = &[
        ("toggle_button", WidgetKind::ToggleButton),
        ("splitter", WidgetKind::Splitter),
        ("tab_widget", WidgetKind::TabWidget),
        ("tree_view", WidgetKind::TreeView),
        // The spelled-differently rows.
        ("date_edit", WidgetKind::DatePicker),
        ("date_time_edit", WidgetKind::DateTimePicker),
        ("tool_box", WidgetKind::Toolbox),
        ("lcd_number", WidgetKind::LCDNumber),
        ("qr_code", WidgetKind::QRCode),
    ];
    for (name, kind) in cases {
        let widget = factory
            .create(name, Rect::new(0, 0, 120, 32), "matrix")
            .unwrap_or_else(|| panic!("`{name}` must be constructible in a full build"));
        assert_eq!(widget.kind(), *kind, "`{name}` must build {kind:?}");
        assert_eq!(
            rust_widgets::widget::capability::factory_name_for_kind(*kind),
            Some(*name),
            "{kind:?} must be nameable under the registered spelling"
        );
    }
}

/// The alias registry is the designer's name surface: an alias the matrix lists must resolve to
/// a name the factory answers, or a document would name a control that cannot be built.
#[test]
fn every_alias_resolves_to_a_registered_name() {
    let factory = WidgetFactory::new_with_defaults();
    for row in rust_widgets::widget::capability::ALIAS_OF {
        assert_eq!(
            rust_widgets::widget::capability::resolve(row.alias),
            Some(row.alias_of),
            "`{}` must resolve to `{}`",
            row.alias,
            row.alias_of
        );
        assert!(
            factory.capability(row.alias_of).is_some(),
            "`{}` resolves to `{}`, which is not a registered name",
            row.alias,
            row.alias_of
        );
    }
}
