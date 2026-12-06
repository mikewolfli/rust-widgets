// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S7-01: a form journey over the headless UAT channel.
//!
//! Open a form → fill fields → feed an invalid value and observe the control's validation →
//! submit → persist the submitted state in the host's model.
//!
//! # What "validation" means here
//!
//! The journey uses a real `SpinBox` bounded to `0..=10` and types `999`. The control repairs the
//! parsed value to its maximum on commit, which is the same contract a keyboard user sees; the
//! assertion reads the published `value` property, so it cannot pass on a private field that
//! disagrees with the document.
//!
//! # What "state persists" means here
//!
//! `Binding<T>` is the host's model store (`src/data_binding`). On submit the journey copies the
//! control's published values into it and reads them back — the data_binding half of the plan's
//! "状态落库".
//!
//! `#![cfg(full_widgets)]`: the stub platform, runtime mount API and software painter exist only on
//! an unstripped device profile.

#![cfg(full_widgets)]

mod uat_headless;

use std::sync::atomic::Ordering;

use rust_widgets::core::{Point, Rect};
use rust_widgets::data_binding::Binding;
use rust_widgets::event::{key_codes, Event};
use rust_widgets::widget::capability::{read_widget_property_by_id, CapabilityValue};
use rust_widgets::widget::input_widgets::spinbox::SpinBox;
use rust_widgets::widget::{Button, LineEdit};

use uat_headless::HeadlessScene;

#[test]
fn a_form_journey_fills_fields_repairs_bad_input_and_submits() {
    let mut scene = HeadlessScene::open("UAT form", 320, 240);
    let name = scene.mount(LineEdit::new(Rect::new(16, 48, 260, 28)));
    let quantity = scene.mount(SpinBox::new(Rect::new(16, 92, 120, 28)));
    let submit = scene.mount(Button::new("Submit".to_string(), Rect::new(16, 140, 120, 32)));
    let clicks = scene.count_signal(submit, "clicked");

    // The host's model: what a real application would persist on submit.
    let stored_name = Binding::new(String::new());
    let stored_quantity = Binding::new(0i64);

    let empty = scene.snapshot("form-empty");
    scene.assert_repaint_is_stable("form-empty-stable");

    // Fill the text field.
    scene.focus(name);
    scene.type_text(name, "Ada Lovelace");
    assert_eq!(scene.text_of(name), "Ada Lovelace", "typed characters reach the field");

    // Invalid input: the quantity field is bounded 0..=10, and 999 is repaired to the maximum.
    assert!(rust_widgets::set_widget_range(quantity, 0.0, 10.0), "the field publishes a range");
    scene.focus(quantity);
    scene.type_text(quantity, "999");
    scene.key(quantity, &Event::KeyPress { key: key_codes::ENTER, modifiers: 0 });
    assert_eq!(
        read_widget_property_by_id(quantity, "value"),
        Ok(CapabilityValue::Int(10)),
        "an out-of-range value is repaired to the maximum, not accepted"
    );
    scene.assert_changed_since(&empty, "form-filled");

    // Submit, then persist exactly what the controls published.
    scene.click(Point::new(16 + 60, 140 + 16));
    assert_eq!(clicks.load(Ordering::SeqCst), 1, "the submit button fires exactly once");

    stored_name.set(scene.text_of(name));
    let quantity_value = match read_widget_property_by_id(quantity, "value") {
        Ok(CapabilityValue::Int(value)) => value,
        other => panic!("the spin box must publish an integer `value`, got {other:?}"),
    };
    stored_quantity.set(quantity_value);

    assert_eq!(stored_name.get(), "Ada Lovelace", "the submitted name reaches the model");
    assert_eq!(stored_quantity.get(), 10, "the repaired value reaches the model");

    scene.close();
}
