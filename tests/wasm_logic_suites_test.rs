// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S6-04: ten pure-logic suites that run **in** the wasm runtime, not merely compile for it.
//!
//! # Why this is separate from the native tests
//!
//! A `cargo check --target wasm32-unknown-unknown` proves the crate compiles for the browser; it
//! does not run a line of it. These tests are `#[wasm_bindgen_test]` functions executed by the real
//! wasm runtime (Node here), so a subsystem that links but misbehaves there — a float helper, an
//! `Instant` substitution, a `RefCell` re-entry — fails here instead of in a user's browser.
//!
//! # Which subsystems, and why `json` is absent
//!
//! The suites are the pure-logic halves of `style`, `layout`, `signal` and `data_binding`: no widget
//! tree or window. A separate session regression also exercises the platform frame driver.
//!
//! The plan also names `json`. `crate::json` is gated on `full_widgets` (`src/lib.rs`), and the
//! wasm profile has no device profile (`build.rs` sets `full_widgets` only for
//! `desktop`/`tablet`/`mobile`), so the JSON module does not exist in this build. Rather than test
//! `serde_json` and call it our subsystem, the tenth suite is a second `data_binding` case; the gap
//! is recorded in `docs/plans/blue32.md` §8A (S6-04) as a profile fact.
//!
//! # Running it
//!
//! ```text
//! wasm-pack test --node --no-default-features --features wasm
//! ```
//!
//! `wasm-bindgen-test` is a wasm-only dev-dependency, so native test builds are unchanged.

#![cfg(target_arch = "wasm32")]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use wasm_bindgen_test::*;

use rust_widgets::core::{Color, Point};
use rust_widgets::data_binding::{Binding, ObservableList};
use rust_widgets::layout::AspectRatioLayout;
use rust_widgets::signal::Signal;
use rust_widgets::style::{CssParser, Gradient, GradientStop};

// Node.js is the wasm-bindgen-test default, so no `wasm_bindgen_test_configure!` is needed.

#[wasm_bindgen_test]
fn detached_frame_session_cannot_run_work_from_a_restart() {
    use rust_widgets::platform::main_thread::{begin_session, schedule_in};

    let running = AtomicBool::new(false);
    let old = begin_session(&running).expect("session must start").detach();
    let first = Arc::new(AtomicBool::new(false));
    let first_flag = Arc::clone(&first);
    schedule_in(Duration::ZERO, move || first_flag.store(true, Ordering::SeqCst));
    old.with_frame(|| rust_widgets::drive_frame(0));
    assert!(first.load(Ordering::SeqCst), "the detached session must remain active");

    assert!(old.end(&running));
    let next = Arc::new(AtomicBool::new(false));
    let next_flag = Arc::clone(&next);
    schedule_in(Duration::ZERO, move || next_flag.store(true, Ordering::SeqCst));
    let new = begin_session(&running).expect("next session must start");
    old.with_frame(|| rust_widgets::drive_frame(0));
    assert!(!next.load(Ordering::SeqCst), "an old callback cannot run new work");
    assert!(!old.end(&running), "an old callback cannot end the new session");
    new.token().with_frame(|| rust_widgets::drive_frame(0));
    assert!(next.load(Ordering::SeqCst), "the new session must run its own work");
}

// ── style ──────────────────────────────────────────────────────────────────

#[wasm_bindgen_test]
fn a_gradient_returns_its_endpoint_colours() {
    let black = Color::rgb(0, 0, 0);
    let white = Color::rgb(255, 255, 255);
    let gradient = Gradient::linear(Point::new(0, 0), Point::new(10, 0))
        .with_stops(vec![GradientStop::new(0.0, black), GradientStop::new(1.0, white)]);

    assert!(gradient.is_valid(), "two ordered stops form a valid ramp");
    assert_eq!(gradient.interpolate(0.0), black, "position 0 is the first stop");
    assert_eq!(gradient.interpolate(1.0), white, "position 1 is the last stop");
}

#[wasm_bindgen_test]
fn a_selector_parses_and_a_property_name_is_checked() {
    assert!(CssParser::parse_selector(".button").is_some(), "a class selector must parse");
    assert!(
        CssParser::is_known_property("color"),
        "`color` is a property the stylesheet can apply"
    );
    assert!(
        !CssParser::is_known_property("definitely_not_a_property"),
        "an unknown property must not be treated as known"
    );
}

#[wasm_bindgen_test]
fn a_gradient_stop_position_is_clamped_to_the_ramp() {
    assert_eq!(GradientStop::normalized_position(-1.0), 0.0);
    assert_eq!(GradientStop::normalized_position(0.5), 0.5);
    assert_eq!(GradientStop::normalized_position(2.0), 1.0);
}

// ── layout ─────────────────────────────────────────────────────────────────

#[wasm_bindgen_test]
fn an_aspect_ratio_layout_keeps_the_value_it_was_built_with() {
    let ratio = AspectRatioLayout::new(1.5, true);
    assert_eq!(ratio.aspect_ratio(), 1.5);
    assert!(ratio.respect_parent());
}

#[wasm_bindgen_test]
fn an_aspect_ratio_layout_setter_round_trips() {
    let mut ratio = AspectRatioLayout::new(1.0, false);
    ratio.set_aspect_ratio(2.25);
    ratio.set_respect_parent(true);
    assert_eq!(ratio.aspect_ratio(), 2.25);
    assert!(ratio.respect_parent());
}

// ── signal ─────────────────────────────────────────────────────────────────

#[wasm_bindgen_test]
fn a_signal_delivers_to_every_subscriber() {
    let signal = Signal::<i32>::new();
    let seen = Arc::new(AtomicUsize::new(0));
    for _ in 0..2 {
        let sink = Arc::clone(&seen);
        signal.connect(move |_value| {
            sink.fetch_add(1, Ordering::SeqCst);
        });
    }
    signal.emit(7);
    assert_eq!(seen.load(Ordering::SeqCst), 2, "both slots must receive the emission");
}

#[wasm_bindgen_test]
fn a_disconnected_slot_stops_receiving() {
    let signal = Signal::<i32>::new();
    let seen = Arc::new(AtomicUsize::new(0));
    let sink = Arc::clone(&seen);
    let handle = signal.connect(move |_value| {
        sink.fetch_add(1, Ordering::SeqCst);
    });
    assert!(signal.disconnect(handle), "a live handle disconnects");
    signal.emit(1);
    assert_eq!(seen.load(Ordering::SeqCst), 0, "a disconnected slot must not run");
}

// ── data_binding ───────────────────────────────────────────────────────────

#[wasm_bindgen_test]
fn a_binding_holds_the_value_it_was_set_to() {
    let binding = Binding::new(3u32);
    assert_eq!(binding.get(), 3);
    binding.set(11);
    assert_eq!(binding.get(), 11);
}

#[wasm_bindgen_test]
fn an_observable_list_pushes_and_removes_in_order() {
    let mut list = ObservableList::new();
    list.push(1i32);
    list.push(2);
    list.insert(1, 3);
    assert_eq!(list.len(), 3);
    assert_eq!(list.get(1), Some(&3));
    assert_eq!(list.remove(1), 3);
    assert_eq!(list.iter().copied().collect::<Vec<_>>(), vec![1, 2]);
}

#[wasm_bindgen_test]
fn an_observable_list_clear_empties_it() {
    let mut list = ObservableList::with_items(vec![1i32, 2, 3]);
    list.clear();
    assert!(list.is_empty());
    assert_eq!(list.len(), 0);
}
