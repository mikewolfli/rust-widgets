// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S5-04: the shared gesture composers, each pinned by the event it produces.
//!
//! `tests/gesture_sim/mod.rs` is the composer; this file is its acceptance. Asserting the
//! *produced* `Event` matters: a composer that stops short (no release, no timer tick) still runs,
//! and a test that only asserted "no panic" would keep passing.
//!
//! `#![cfg(full_widgets)]`: the mounted-drag case needs the widget registry the runtime chain walks.

#![cfg(full_widgets)]

mod gesture_sim;

use gesture_sim::GestureSim;
use rust_widgets::core::{Point, Rect};
use rust_widgets::event::{DoubleClickTracker, Event};
use rust_widgets::gesture::tuning;
use rust_widgets::widget::runtime::{register, unregister};
use rust_widgets::widget::GroupBox;

fn at() -> Point {
    Point::new(40, 40)
}

#[test]
fn a_composed_tap_is_a_tap() {
    let mut sim = GestureSim::new();
    match sim.tap(at()) {
        Some(Event::Tap { pos }) => assert_eq!(pos, at()),
        other => panic!("a touch down-and-up at one point must be a Tap, got {other:?}"),
    }
}

#[test]
fn a_composed_double_tap_is_a_double_tap() {
    let mut sim = GestureSim::new();
    match sim.double_tap(at()) {
        Some(Event::DoubleTap { pos }) => assert_eq!(pos, at()),
        other => panic!("two taps inside the engine interval must be a DoubleTap, got {other:?}"),
    }
}

#[test]
fn a_long_press_fires_only_after_the_engine_threshold() {
    // The negative half first: one millisecond short of the threshold must not fire, or the
    // composer would be proving nothing about timing.
    let mut sim = GestureSim::new();
    assert!(sim.feed(Event::TouchBegin { pos: at(), touch_id: 1 }).is_none());
    sim.advance(tuning().long_press_min_ms.saturating_sub(1));
    assert!(
        sim.feed(Event::Timer { id: 0 }).is_none(),
        "one millisecond short of the threshold must not fire"
    );

    // The composer's own path, which advances past the threshold.
    let mut sim = GestureSim::new();
    match sim.long_press(at()) {
        Some(Event::LongPress { pos }) => assert_eq!(pos, at()),
        other => panic!("a held finger past the threshold must be a LongPress, got {other:?}"),
    }
}

#[test]
fn a_pinch_outward_reports_a_scale_above_one() {
    let mut sim = GestureSim::new();
    let centre = Point::new(100, 100);
    match sim.pinch(centre, 40, 160, 4) {
        Some(Event::Pinch { scale, .. }) => {
            assert!(scale > 1.0, "fingers moving apart report scale > 1, got {scale}");
        }
        other => panic!("two fingers moving apart must be a Pinch, got {other:?}"),
    }
}

#[test]
fn a_mounted_drag_is_delivered_through_the_window_chain() {
    let root = register(Box::new(GroupBox::new(Rect::new(0, 0, 400, 300)))).expect("registry");
    let mut sim = GestureSim::new();
    let delivered = sim.drag(root, Point::new(20, 20), Point::new(200, 120), 5);
    assert!(delivered, "every event of the drag must be delivered to the tree");
    unregister(root);
}

#[test]
fn a_double_click_is_judged_by_the_engine_interval() {
    let mut sim = GestureSim::new();
    let mut tracker = DoubleClickTracker::new();
    let inside = tuning().double_tap_timeout_ms / 2;
    assert!(
        sim.double_click(&mut tracker, 7, at(), inside),
        "two presses inside the interval are a double click"
    );

    let mut sim = GestureSim::new();
    let mut tracker = DoubleClickTracker::new();
    let outside = tuning().double_tap_timeout_ms + 1;
    assert!(
        !sim.double_click(&mut tracker, 7, at(), outside),
        "a gap past the interval is two single clicks"
    );
}
