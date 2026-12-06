// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

#![cfg(full_widgets)]

//! B32-S7-05: a dialog-stack journey — MessageBox → FileDialog → Popover, then Escape
//! pops exactly one layer at a time (the S3-02 Esc stack).
//!
//! # What the user story is
//!
//! A host opens a question, then opens a file chooser above it, then opens a small popover
//! above that. The user presses Escape three times. Each press must close the layer they can
//! see, and must leave every layer underneath untouched.
//!
//! # Which public contracts this drives
//!
//! * The runtime's modal stack (`enter_modal` / `exit_modal` / `active_modal` / `modal_blocks`)
//!   is the input-ownership order. It is what makes "the press reaches the top layer only" true:
//!   `dispatch_event` refuses an id outside the top modal, so this journey also proves that a
//!   key aimed at a covered layer is not delivered.
//! * Each control's own Escape arm is what actually changes its state:
//!   `FileDialog::reject` hides itself, `Popover::hide` dismisses itself, and `MessageBox`
//!   activates its reject button.
//! * Open/closed state is read back through the published capability route
//!   (`read_widget_property_by_id`), not through private fields.
//!
//! # Recorded public-API boundaries (no invented APIs)
//!
//! 1. **MessageBox does not dismiss itself.** Its own docs state that `click_button` (and
//!    therefore the Enter/Escape arms) emits `rejected` but leaves the box on screen, so the
//!    owner closes it. The journey asserts the box is still visible after Escape, observes the
//!    published `rejected` signal, and only then hides it through the base `visible` property.
//! 2. **FileDialog and Popover close themselves, but neither pops the runtime stack.** Their
//!    `reject`/`hide` paths do not call `exit_modal`; the runtime documents `exit_modal` as how
//!    a caller closes a modal it opened. The journey therefore performs the host's half of the
//!    contract (`exit_modal`) after each control has closed, and asserts that the next Escape
//!    reaches the layer below only once that pop has happened.
//! 3. **Popover publishes `shown`, not `visible`, for its popup state.** That is the property
//!    its capability contract declares, so that is what is asserted.
//! 4. **FileDialog has no `open` method.** Its open state is the inherited base `visible`
//!    property (its constructors create a visible dialog; `reject` hides it). The journey opens
//!    it through that published property.
//!
//! No sleeps, threads, file system, or network are used: the scene paints synchronously and the
//! two animation drivers (MessageBox's reveal and Popover's unfold) are settled with `tick`.

mod uat_headless;

use std::sync::atomic::Ordering;

use rust_widgets::core::{ObjectId, Rect};
use rust_widgets::event::{key_codes, Event};
use rust_widgets::platform::with_platform;
use rust_widgets::widget::capability::{
    read_widget_property_by_id, write_widget_property_by_id, CapabilityValue,
};
use rust_widgets::widget::dialog::{FileDialog, MessageBox, Popover};
use rust_widgets::widget::runtime::{self, with_widget_mut};
use rust_widgets::widget::Widget;

use uat_headless::HeadlessScene;

/// Reads a published boolean property.
fn flag(scene: &HeadlessScene, id: ObjectId, property: &str) -> bool {
    match with_platform(scene.backend, || read_widget_property_by_id(id, property)) {
        Ok(CapabilityValue::Bool(value)) => value,
        other => panic!("`{property}` must be a readable bool property, got {other:?}"),
    }
}

/// Writes a published boolean property.
fn set_flag(scene: &HeadlessScene, id: ObjectId, property: &str, value: bool) {
    let result = with_platform(scene.backend, || {
        write_widget_property_by_id(id, property, CapabilityValue::Bool(value))
    });
    assert!(result.is_ok(), "`{property}` must be a writable bool property: {result:?}");
}

/// Delivers an event to `target` through the runtime, reporting whether it was delivered.
///
/// A covered modal is refused by `dispatch_event` itself (it returns `false`), which is the
/// behaviour this journey relies on to prove that Escape reaches only the top layer.
fn deliver(scene: &HeadlessScene, target: ObjectId, event: &Event) -> bool {
    with_platform(scene.backend, || runtime::dispatch_event(target, event))
}

/// Runs a control's animation driver to rest.
///
/// The headless harness paints synchronously and does not own a frame clock, so the journey
/// advances the two reveal drivers itself. The loop is bounded, so a driver that never settled
/// would fail the journey rather than hang it.
fn settle(id: ObjectId) {
    let settled = with_widget_mut(id, |widget| {
        for _ in 0..240 {
            if !widget.tick(1000) {
                return true;
            }
        }
        false
    });
    assert_eq!(settled, Some(true), "a mounted control must settle its animation");
}

#[test]
fn a_dialog_stack_pops_one_layer_per_escape() {
    runtime::clear_modals();
    let mut scene = HeadlessScene::open("UAT dialog stack", 640, 480);

    // ── Build the three layers, closed, and subscribe to their published outcomes. ──
    //
    // The stack is created bottom first. Rectangles overlap on purpose: this is a stack of
    // overlays over one page, not three panels laid out side by side.
    let mut message =
        MessageBox::question(Rect::new(24, 24, 320, 176), "Save changes?", "Discard the draft?");
    message.hide();
    let message_id = scene.mount(message);
    let message_rejected = scene.count_signal(message_id, "rejected");
    let message_accepted = scene.count_signal(message_id, "accepted");
    assert!(!flag(&scene, message_id, "visible"), "the journey starts with the box closed");

    let mut file = FileDialog::open_file(Rect::new(96, 96, 460, 320));
    file.hide();
    let file_id = scene.mount(file);
    let file_rejected = scene.count_signal(file_id, "rejected");
    let file_accepted = scene.count_signal(file_id, "accepted");
    assert!(!flag(&scene, file_id, "visible"), "the journey starts with the chooser closed");

    let popover = Popover::new(Rect::new(160, 64, 260, 180));
    let popover_id = scene.mount(popover);
    let popover_shown = scene.count_signal(popover_id, "shown");
    let popover_dismissed = scene.count_signal(popover_id, "dismissed");
    assert!(!flag(&scene, popover_id, "shown"), "the journey starts with the popover closed");

    // ── Layer 1: the message box opens and owns input. ──
    set_flag(&scene, message_id, "visible", true);
    assert!(flag(&scene, message_id, "visible"));
    assert!(flag(&scene, message_id, "modal"), "the box publishes its modal intent");
    assert!(runtime::enter_modal(message_id), "a mounted box joins the runtime modal stack");
    assert_eq!(runtime::active_modal(), Some(message_id));
    assert!(!runtime::modal_blocks(message_id), "the top modal is live, not blocked");

    // ── Layer 2: the file dialog opens above the box. ──
    set_flag(&scene, file_id, "visible", true);
    assert!(flag(&scene, file_id, "visible"));
    assert!(flag(&scene, file_id, "modal"), "the chooser publishes its modal intent");
    assert!(runtime::enter_modal(file_id), "the chooser becomes the input owner");
    assert_eq!(runtime::active_modal(), Some(file_id));
    assert!(!runtime::modal_blocks(file_id), "the new top is live");
    assert!(runtime::modal_blocks(message_id), "and the box underneath is covered");

    // ── Layer 3: the popover opens above the file dialog. ──
    //
    // `shown` is the popover's published popup state; the capability contract reserves `visible`
    // for the inherited base flag.
    set_flag(&scene, popover_id, "shown", true);
    assert!(flag(&scene, popover_id, "shown"));
    assert_eq!(popover_shown.load(Ordering::SeqCst), 1, "showing publishes `shown` once");
    assert!(runtime::enter_modal(popover_id), "the popover becomes the top overlay");
    assert_eq!(runtime::active_modal(), Some(popover_id));
    assert!(!runtime::modal_blocks(popover_id), "the top overlay is live");
    assert!(runtime::modal_blocks(file_id), "the chooser underneath is covered");
    assert!(runtime::modal_blocks(message_id), "and the box is covered too");
    assert!(runtime::is_modal_active());

    // Settle the two reveal drivers, then paint once. The first paint also warms the shared
    // modal-scrim stack, so the snapshot below is a settled frame and can be compared stably.
    settle(message_id);
    settle(popover_id);
    let warm = scene.frame();
    assert!(!warm.is_empty(), "the open stack must paint pixels");
    let all_open = scene.snapshot("uat-dialog-stack-open");
    scene.assert_repaint_is_stable("uat-dialog-stack-open-stable");

    let escape = Event::KeyPress { key: key_codes::ESCAPE, modifiers: 0 };

    // ── Escape #1: the popover is visible, so it closes; nothing below changes. ──
    assert!(
        !deliver(&scene, message_id, &escape),
        "Escape aimed at the bottom layer must be refused while two layers cover it"
    );
    assert!(
        !deliver(&scene, file_id, &escape),
        "Escape aimed at the middle layer must be refused while the popover covers it"
    );
    assert!(
        flag(&scene, message_id, "visible") && flag(&scene, file_id, "visible"),
        "a refused Escape must not close a covered layer"
    );

    assert!(deliver(&scene, popover_id, &escape), "the top overlay receives Escape");
    assert!(!flag(&scene, popover_id, "shown"), "the popover closes itself");
    assert_eq!(popover_dismissed.load(Ordering::SeqCst), 1, "hiding publishes `dismissed` once");
    assert!(flag(&scene, file_id, "visible"), "the chooser underneath stays open");
    assert!(flag(&scene, message_id, "visible"), "and the box underneath stays open");

    // The control closed, but the host still owns the stack entry: the runtime keeps naming the
    // hidden popover as the input owner until `exit_modal` pops it. That is the documented split
    // between a control's own close and the stack the host manages.
    assert_eq!(runtime::active_modal(), Some(popover_id));
    assert!(
        !deliver(&scene, file_id, &escape),
        "the closed top still owns the stack until the host pops it"
    );
    assert!(runtime::exit_modal(popover_id), "the host pops the closed layer");
    assert_eq!(runtime::active_modal(), Some(file_id), "and the chooser becomes the top");
    assert!(!runtime::modal_blocks(file_id));

    settle(popover_id);
    scene.assert_changed_since(&all_open, "uat-dialog-stack-without-popover");

    // ── Escape #2: the file dialog is visible, so it rejects and hides. ──
    assert!(
        !deliver(&scene, message_id, &escape),
        "Escape aimed at the box must be refused while the chooser covers it"
    );
    assert!(flag(&scene, message_id, "visible"), "the covered box stays open");

    assert!(deliver(&scene, file_id, &escape), "the top dialog receives Escape");
    assert!(!flag(&scene, file_id, "visible"), "FileDialog::reject hides the dialog");
    assert_eq!(file_rejected.load(Ordering::SeqCst), 1, "rejecting publishes `rejected` once");
    assert_eq!(file_accepted.load(Ordering::SeqCst), 0, "Escape is not an accept");
    assert!(flag(&scene, message_id, "visible"), "the box underneath stays open");

    assert_eq!(runtime::active_modal(), Some(file_id));
    assert!(
        !deliver(&scene, message_id, &escape),
        "the closed chooser still owns the stack until the host pops it"
    );
    assert!(runtime::exit_modal(file_id), "the host pops the closed middle layer");
    assert_eq!(runtime::active_modal(), Some(message_id), "and the box becomes the top");
    assert!(!runtime::modal_blocks(message_id));

    scene.assert_changed_since(&all_open, "uat-dialog-stack-without-file-dialog");

    // ── Escape #3: the message box is visible and answers with its reject button. ──
    assert!(deliver(&scene, message_id, &escape), "the last layer receives Escape");
    assert_eq!(
        message_rejected.load(Ordering::SeqCst),
        1,
        "Escape activates Cancel/No/Close and publishes `rejected` once"
    );
    assert_eq!(message_accepted.load(Ordering::SeqCst), 0, "Escape is not an accept");
    assert!(
        flag(&scene, message_id, "visible"),
        "a MessageBox does not dismiss itself; the host closes it after observing `rejected`"
    );
    assert_eq!(runtime::active_modal(), Some(message_id));

    // The host's documented response to `rejected`: close the box, then pop its stack entry.
    set_flag(&scene, message_id, "visible", false);
    assert!(!flag(&scene, message_id, "visible"), "the host closed the box");
    settle(message_id);
    assert!(runtime::exit_modal(message_id), "the host pops the last layer");
    assert_eq!(runtime::active_modal(), None, "the stack is empty");
    assert!(!runtime::is_modal_active());

    scene.assert_changed_since(&all_open, "uat-dialog-stack-empty");
    scene.assert_repaint_is_stable("uat-dialog-stack-empty-stable");

    scene.close();
    runtime::clear_modals();
}
