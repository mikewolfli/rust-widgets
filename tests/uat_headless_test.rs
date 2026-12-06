// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S6-01: the first journey over the headless UAT channel.
//!
//! This is the proof that [`uat_headless`] is a working base rather than a description: a real
//! window in a stub backend, a mounted tree, typed input through the runtime, a click through the
//! full pointer chain, and pixels read back from a `SoftwarePaintBackend` and compared with
//! `Snapshot::compare`. The S7 journeys build on the same scene.
//!
//! The journey is deliberately a *form*: type into a field, submit, observe the effect. It
//! exercises both input channels (text and pointer) and both halves of the visual claim (the frame
//! is deterministic when nothing changes, and changes when something does).
//!
//! `#![cfg(full_widgets)]`: the stub platform, the runtime mount API and the software paint
//! backend all exist only on a real, unstripped device profile.

#![cfg(full_widgets)]

mod uat_headless;

use std::sync::atomic::Ordering;

use rust_widgets::core::{Point, Rect};
use rust_widgets::widget::{Button, LineEdit};

use uat_headless::HeadlessScene;

#[test]
fn a_form_journey_types_into_a_field_and_submits_it() {
    let mut scene = HeadlessScene::open("UAT form", 240, 160);
    let field = scene.mount(LineEdit::new(Rect::new(12, 44, 200, 24)));
    let submit = scene.mount(Button::new("Submit".to_string(), Rect::new(12, 84, 100, 28)));
    let clicks = scene.count_signal(submit, "clicked");

    // A scene that has not been touched must paint the same frame twice; otherwise the
    // before/after comparison below could pass on noise rather than on the interaction.
    let empty = scene.snapshot("uat-form-empty");
    scene.assert_repaint_is_stable("uat-form-empty-stable");

    scene.focus(field);
    scene.type_text(field, "Ada");
    assert_eq!(scene.text_of(field), "Ada", "typed characters must reach the field's value");
    scene.assert_changed_since(&empty, "uat-form-filled");

    // The button is 100x28 at (12, 84): its centre is (62, 98).
    scene.click(Point::new(62, 98));
    assert_eq!(clicks.load(Ordering::SeqCst), 1, "the submit button must fire exactly once");

    scene.close();
}
