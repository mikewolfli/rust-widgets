// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! Each `fonts-*` feature must compile exactly one payload, and that payload must be a real
//! OpenType container rather than an empty byte slice (the failure mode a wrong `include_bytes!`
//! path would otherwise hide until text rendering produced nothing).

#![allow(clippy::needless_return)]

/// The four SFNT magic numbers: TrueType outlines, CFF outlines, and Apple's two spellings.
///
/// Only the feature-gated tests call this helper, so a build that selects no font payload does
/// not compile it at all.
#[cfg(any(
    feature = "latin",
    feature = "arabic",
    feature = "cjk",
    feature = "emoji",
    feature = "cjk-shard-latin",
    feature = "cjk-shard-symbols",
    feature = "cjk-shard-kana",
    feature = "cjk-shard-fullwidth",
    feature = "cjk-shard-han"
))]
fn is_sfnt(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return false;
    }
    matches!(&bytes[..4], [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true" | b"typ1")
}

#[cfg(feature = "latin")]
#[test]
fn the_latin_payload_is_an_opentype_face() {
    assert!(is_sfnt(rust_widgets_font::latin::FONT));
}

#[cfg(feature = "arabic")]
#[test]
fn the_arabic_payload_is_an_opentype_face() {
    assert!(is_sfnt(rust_widgets_font::arabic::FONT));
}

#[cfg(feature = "cjk")]
#[test]
fn the_cjk_payload_is_an_opentype_face() {
    assert!(is_sfnt(rust_widgets_font::cjk::FONT));
}

#[cfg(feature = "emoji")]
#[test]
fn the_emoji_payload_is_an_opentype_face() {
    // Colour emoji are OUTLINE-less bitmaps, but the container is still SFNT.
    assert!(is_sfnt(rust_widgets_font::emoji::FONT));
}

#[cfg(feature = "cjk-shard-latin")]
#[test]
fn the_latin_shard_is_an_opentype_face() {
    assert!(is_sfnt(rust_widgets_font::cjk_shard_latin::FONT));
}

#[cfg(feature = "cjk-shard-symbols")]
#[test]
fn the_symbols_shard_is_an_opentype_face() {
    assert!(is_sfnt(rust_widgets_font::cjk_shard_symbols::FONT));
}

#[cfg(feature = "cjk-shard-kana")]
#[test]
fn the_kana_shard_is_an_opentype_face() {
    assert!(is_sfnt(rust_widgets_font::cjk_shard_kana::FONT));
}

#[cfg(feature = "cjk-shard-fullwidth")]
#[test]
fn the_fullwidth_shard_is_an_opentype_face() {
    assert!(is_sfnt(rust_widgets_font::cjk_shard_fullwidth::FONT));
}

#[cfg(feature = "cjk-shard-han")]
#[test]
fn the_han_shard_is_an_opentype_face() {
    assert!(is_sfnt(rust_widgets_font::cjk_shard_han::FONT));
}
