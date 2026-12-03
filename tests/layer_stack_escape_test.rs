// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! S3-02: with two modal layers open, one Esc closes exactly the top layer.
//!
//! # What this pins
//!
//! Each dialog has its own Escape arm and its own `close`; the *stack* rule is what a user
//! feels when a prompt opens over another prompt. The runtime's modal stack is the single
//! source of that rule: `dispatch_event` refuses anything outside the top modal
//! (`modal_blocks`), so a key press aimed at the lower layer cannot close it while the
//! upper one is up. The lower layer becomes reachable again only after the top closes.
//!
//! The Escape fallback itself (no cancellation marker → reject) is covered by
//! `dialog_widget.rs::escape_falls_back_to_reject_and_enter_to_the_first_button`; this file
//! covers the cross-layer behaviour that test cannot see.

#![cfg(all(
    any(feature = "desktop", feature = "tablet", feature = "mobile"),
    not(any(feature = "mini", feature = "embedded"))
))]

use rust_widgets::app::{App, WidgetHandle};
use rust_widgets::core::ObjectId;
use rust_widgets::event::{key_codes, Event};
use rust_widgets::widget::dialog::dialog_widget::Dialog;
use rust_widgets::widget::runtime;

/// Opens the mounted dialog behind `id` (the handle layer has no `open`).
fn open(id: ObjectId) {
    let opened = runtime::with_widget_mut(id, |widget| {
        let any: &mut dyn core::any::Any = widget;
        match any.downcast_mut::<Dialog>() {
            Some(dialog) => {
                dialog.open();
                true
            }
            None => false,
        }
    });
    assert_eq!(opened, Some(true), "the id must be a mounted Dialog");
}

fn escape() -> Event {
    Event::key_press(key_codes::ESCAPE, 0)
}

#[test]
fn one_escape_closes_only_the_top_modal() {
    let app = App::new();
    let win = app.new_window("layers", 0, 0, 480, 360);
    let bottom = win.new_dialog("bottom", 20, 20, 240, 160);
    let top = win.new_dialog("top", 60, 60, 240, 160);

    open(bottom.raw_id());
    open(top.raw_id());
    assert!(bottom.is_visible() && top.is_visible());

    // The lower layer is blocked while the upper one is up; a key aimed at it is refused.
    assert!(runtime::modal_blocks(bottom.raw_id()));
    assert!(!runtime::dispatch_event(bottom.raw_id(), &escape()));
    assert!(bottom.is_visible(), "the lower layer must not close while covered");

    // The top layer owns the key and closes.
    assert!(runtime::dispatch_event(top.raw_id(), &escape()));
    assert!(!top.is_visible(), "the top layer closes on the first Escape");
    assert!(bottom.is_visible(), "and only the top layer closes");

    // With the stack popped, the lower layer is reachable again.
    assert!(!runtime::modal_blocks(bottom.raw_id()));
    assert!(runtime::dispatch_event(bottom.raw_id(), &escape()));
    assert!(!bottom.is_visible());
}

#[test]
fn escape_on_the_lower_layer_does_nothing_while_the_top_is_open() {
    let app = App::new();
    let win = app.new_window("layers-2", 0, 0, 480, 360);
    let first = win.new_dialog("first", 10, 10, 240, 160);
    let second = win.new_dialog("second", 40, 40, 240, 160);
    let third = win.new_dialog("third", 70, 70, 240, 160);

    open(first.raw_id());
    open(second.raw_id());
    open(third.raw_id());

    // Keys aimed at either covered layer are refused; only the third responds.
    assert!(!runtime::dispatch_event(first.raw_id(), &escape()));
    assert!(!runtime::dispatch_event(second.raw_id(), &escape()));
    assert!(first.is_visible() && second.is_visible() && third.is_visible());

    assert!(runtime::dispatch_event(third.raw_id(), &escape()));
    assert!(!third.is_visible());
    assert!(first.is_visible() && second.is_visible());

    assert!(runtime::dispatch_event(second.raw_id(), &escape()));
    assert!(!second.is_visible());
    assert!(first.is_visible());
}

