// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! The icon tables must agree with each other: one token per `IconName` variant, a fallback entry
//! for every variant, and every alias resolving to a canonical token. These are the invariants the
//! main crate's `Icon` control trusts when it indexes the tables by declaration order.

use std::collections::HashSet;

use rust_widgets_icons::{
    designer_alias, icon_fallback, is_designer_alias, IconName, DESIGNER_ALIASES,
    FALLBACK_GEOMETRY_ENTRIES, UPSTREAM_ALIASES,
};

#[test]
fn the_declaration_order_and_the_token_table_agree() {
    let tokens = IconName::all_tokens();
    assert_eq!(tokens.len(), IconName::ALL.len());
    for (index, name) in IconName::ALL.iter().enumerate() {
        assert_eq!(tokens[index], name.as_str());
        // Round trip: a published token resolves back to the same variant.
        assert_eq!(IconName::from_name(tokens[index]), Some(*name));
    }
}

#[test]
fn every_published_token_is_unique() {
    let mut seen = HashSet::new();
    for name in IconName::ALL {
        assert!(seen.insert(name.as_str()), "duplicate icon token {}", name.as_str());
    }
}

#[test]
fn the_fallback_table_covers_every_variant_densely() {
    let fallback = icon_fallback();
    assert_eq!(fallback.len(), IconName::ALL.len());
    for (index, name) in IconName::ALL.iter().enumerate() {
        assert_eq!(fallback[index].name, name.as_str());
        assert!(fallback[index].grid > 0);
    }
    // The curated prefix is exactly the part that carries polygons; the catalogue tail is empty.
    const {
        assert!(FALLBACK_GEOMETRY_ENTRIES <= IconName::ALL.len());
        assert!(IconName::CURATED_TOKENS <= FALLBACK_GEOMETRY_ENTRIES);
    }
    for entry in &fallback[..FALLBACK_GEOMETRY_ENTRIES] {
        assert!(!entry.contours.is_empty(), "{} has no fallback polygon", entry.name);
    }
    for entry in &fallback[FALLBACK_GEOMETRY_ENTRIES..] {
        assert!(entry.contours.is_empty(), "{} unexpectedly carries a polygon", entry.name);
    }
}

#[test]
fn designer_aliases_resolve_and_are_distinct_from_canonical_tokens() {
    let canonical: HashSet<&str> = IconName::ALL.iter().map(IconName::as_str).collect();
    let mut aliases = HashSet::new();
    for (alias, name) in DESIGNER_ALIASES {
        assert!(aliases.insert(alias), "duplicate designer alias {alias}");
        assert_eq!(designer_alias(alias), Some(name));
        assert!(is_designer_alias(alias));
        assert!(!canonical.contains(alias), "alias {alias} shadows a canonical icon token");
        assert_eq!(name.as_str(), IconName::from_name(name.as_str()).unwrap().as_str());
    }
    assert_eq!(designer_alias("no-such-alias"), None);
    assert!(!is_designer_alias("button"));
}

#[test]
fn upstream_aliases_point_at_published_tokens() {
    let canonical: HashSet<&str> = IconName::ALL.iter().map(IconName::as_str).collect();
    for (alias, name) in UPSTREAM_ALIASES {
        assert!(!alias.is_empty());
        assert!(
            canonical.contains(name.as_str()),
            "upstream alias {alias} points at an unpublished token {}",
            name.as_str()
        );
    }
}

#[cfg(feature = "data")]
#[test]
fn the_svg_table_matches_the_name_table_entry_for_entry() {
    let data = rust_widgets_icons::icon_data();
    assert_eq!(data.len(), IconName::ALL.len());
    for (index, name) in IconName::ALL.iter().enumerate() {
        assert_eq!(data[index].name, name.as_str());
        assert!(data[index].grid > 0);
        assert!(!data[index].paths.is_empty(), "{} has no SVG path", name.as_str());
    }
}
