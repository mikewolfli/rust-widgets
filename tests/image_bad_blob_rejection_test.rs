// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S7-11: a corrupt image blob is rejected as a whole, never partially applied.
//!
//! # Why "partial apply" is the claim
//!
//! A decoder that streams can leave half an image behind when it fails: a surface allocated from the
//! header, a few rows written, then an error. The public contract is `Result<DecodedImage, String>`
//! — there is no image value on an error path — and these tests check the boundary is real rather
//! than merely typed: a bad blob yields an actionable error, and a **later valid decode still
//! succeeds**, which a poisoned cache or a half-initialised global would break.
//!
//! Two realistic corruptions are used: a damaged format signature and a truncated body. Both are
//! things a download or a truncated file produces, and both must be refused.

#![cfg(feature = "image")]

use rust_widgets::image::{decode, encode, DecodedImage, ImageData, ImageFormat};

/// A 1x1 RGBA PNG produced by the crate's own encoder, so the fixture is a real encoded stream.
fn png_1x1() -> Vec<u8> {
    let decoded = DecodedImage::new(ImageFormat::Rgba8, ImageData::Rgba8(vec![10, 20, 30, 255]), 1, 1);
    encode(&decoded, ImageFormat::Png).expect("the crate's encoder produces a PNG")
}

#[test]
fn a_corrupt_signature_is_rejected_and_a_later_valid_decode_still_succeeds() {
    let good = png_1x1();
    assert!(decode(&good).is_ok(), "the fixture must decode before it is corrupted");

    let mut corrupt = good.clone();
    corrupt[0] ^= 0xFF;
    let error = decode(&corrupt).expect_err("a damaged signature must be refused");
    assert!(
        !error.trim().is_empty(),
        "a refusal must say what was wrong; an empty error is not actionable"
    );

    // No partial application: the failed decode left nothing behind that stops a good one.
    let recovered = decode(&good).expect("a valid blob still decodes after a failure");
    assert_eq!(recovered.width, 1);
    assert_eq!(recovered.height, 1);
}

#[test]
fn a_truncated_body_is_rejected() {
    let good = png_1x1();
    let truncated = &good[..good.len() / 2];
    assert!(
        decode(truncated).is_err(),
        "a truncated stream must be refused rather than yielding a partial image"
    );
}
