// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S5-03: keyboard and text input end to end (F-37).
//!
//! Every backend delivers a printable character as `Event::TextInput`, never as a `KeyPress`
//! holding a raw key code — a key code is not a digit on Windows. That makes
//! `dispatch_text_char` the one production-shaped entry for typing, and these tests drive it
//! through the runtime (focus → characters → keys) rather than calling a control's editor API,
//! so a control whose `Event::TextInput` arm is missing fails here.
//!
//! The matrix below is the plan's list: `LineEdit` (max-length truncation over multi-byte text and
//! password echo), `SpinBox` (typed value committed by Enter), `ComboBox` (keyboard stepping),
//! `CodeEditor` (typing into a buffer) and `DateEdit` (arrow keys stepping the active section).
//! Values are read back through the capability property route — the same contract a designer and a
//! view manifest use — so an assertion cannot pass on a type-specific accessor that disagrees with
//! the published property.
//!
//! `#![cfg(full_widgets)]`: the editor and date controls are compiled out of a stripped profile,
//! and the runtime registry the chain needs is `not(alloc_frugal)`. The `CodeEditor` case carries
//! its own `feature = "code-editor"` gate because the device profiles (`desktop`/`tablet`/`mobile`)
//! do not imply the editor switches — only `default` turns them on — and a matrix build of those
//! profiles must still compile the rest of this file.

#![cfg(full_widgets)]

use rust_widgets::core::{ObjectId, Rect};
use rust_widgets::event::key_codes;
use rust_widgets::event::Event;
use rust_widgets::widget::capability::{read_widget_property_by_id, CapabilityValue};
use rust_widgets::widget::runtime::{
    clear_focus, dispatch_event, dispatch_text_char, focus_widget, register, unregister,
};
use rust_widgets::widget::Widget;

/// Mounts `widget` and focuses it, so typing is delivered to it.
fn mount_focused(widget: Box<dyn Widget>) -> ObjectId {
    let id = register(widget).expect("a test thread has a widget registry");
    assert!(focus_widget(id), "the control must accept focus, or typing has no target");
    id
}

fn type_text(id: ObjectId, text: &str) {
    for ch in text.chars() {
        assert!(dispatch_text_char(id, ch), "the character {ch:?} must be delivered");
    }
}

fn key(id: ObjectId, code: u32) {
    assert!(
        dispatch_event(id, &Event::KeyPress { key: code, modifiers: 0 }),
        "the key {code} must be delivered"
    );
}

fn text_of(id: ObjectId) -> String {
    match read_widget_property_by_id(id, "text") {
        Ok(CapabilityValue::String(text)) => text,
        other => panic!("the control must publish a string `text` property, got {other:?}"),
    }
}

#[test]
fn typed_characters_reach_a_line_edit_and_backspace_deletes_the_last_one() {
    use rust_widgets::widget::input_widgets::lineedit::LineEdit;

    let id = mount_focused(Box::new(LineEdit::new(Rect::new(0, 0, 200, 24))));
    type_text(id, "hello");
    assert_eq!(text_of(id), "hello", "every character must reach the field");

    key(id, key_codes::BACKSPACE);
    assert_eq!(text_of(id), "hell", "BACKSPACE deletes the last character, not the field");
    clear_focus();
    unregister(id);
}

#[test]
fn max_length_counts_characters_not_bytes() {
    use rust_widgets::widget::input_widgets::lineedit::LineEdit;

    let id = mount_focused(Box::new(LineEdit::new(Rect::new(0, 0, 200, 24))));
    assert!(
        rust_widgets::set_widget_max_length(id, 3),
        "`max_length` is a published LineEdit property"
    );

    // Three characters, nine UTF-8 bytes. A byte-based limit would accept one character here.
    type_text(id, "日本語");
    assert_eq!(text_of(id), "日本語", "a three-character limit accepts three characters");

    // A fourth character is refused whole: a byte-based truncation would leave a broken `日` and
    // a character-based one keeps the value untouched.
    type_text(id, "x");
    assert_eq!(text_of(id), "日本語", "the limit must not cut a multi-byte character in half");
    clear_focus();
    unregister(id);
}

#[test]
fn password_echo_keeps_the_real_text_and_publishes_the_mode() {
    use rust_widgets::platform::EchoMode;
    use rust_widgets::widget::input_widgets::lineedit::LineEdit;

    let id = mount_focused(Box::new(LineEdit::new(Rect::new(0, 0, 200, 24))));
    assert!(
        rust_widgets::set_widget_echo_mode(id, EchoMode::Password),
        "the field publishes `echo_mode`"
    );
    type_text(id, "s3cret");

    assert_eq!(text_of(id), "s3cret", "the value is the real text, masking is a paint decision");
    assert_eq!(
        read_widget_property_by_id(id, "echo_mode"),
        Ok(CapabilityValue::String(String::from("password"))),
        "the mode is part of the control's published state"
    );
    clear_focus();
    unregister(id);
}

#[test]
fn a_spin_box_types_a_number_and_commits_it_with_enter() {
    use rust_widgets::widget::input_widgets::spinbox::SpinBox;

    let id = mount_focused(Box::new(SpinBox::new(Rect::new(0, 0, 160, 28))));
    type_text(id, "42");
    key(id, key_codes::ENTER);

    assert_eq!(
        read_widget_property_by_id(id, "value"),
        Ok(CapabilityValue::Int(42)),
        "the first typed digit replaces the seeded value, and Enter commits"
    );
    clear_focus();
    unregister(id);
}

#[test]
fn a_combo_box_steps_its_selection_with_the_keyboard() {
    use rust_widgets::widget::input_widgets::combobox::ComboBox;

    let id = mount_focused(Box::new(ComboBox::new(Rect::new(0, 0, 200, 28))));
    for item in ["Alpha", "Beta", "Gamma"] {
        assert!(rust_widgets::combo_box_add_item(id, item), "the item must be added");
    }
    assert!(rust_widgets::combo_box_set_current_index(id, 0), "start on the first row");

    // With the list closed, DOWN steps the value: the closed field has no highlight to move.
    key(id, key_codes::DOWN);
    assert_eq!(
        read_widget_property_by_id(id, "current_index"),
        Ok(CapabilityValue::UInt(1)),
        "DOWN on a closed combo box selects the next row"
    );
    clear_focus();
    unregister(id);
}

#[cfg(feature = "code-editor")]
#[test]
fn a_code_editor_types_at_the_cursor() {
    use rust_widgets::widget::special_widgets::code_editor::CodeEditor;

    let id = mount_focused(Box::new(CodeEditor::new(Rect::new(0, 0, 320, 200))));
    type_text(id, "fn main");

    assert_eq!(text_of(id), "fn main", "typed characters reach the editor buffer");
    clear_focus();
    unregister(id);
}

#[test]
fn a_date_edit_steps_the_active_section_with_the_keyboard() {
    use rust_widgets::widget::advanced_widgets::date_edit::{DateEdit, DateSection};

    let id = mount_focused(Box::new(DateEdit::new(Rect::new(0, 0, 200, 28))));
    let before = match read_widget_property_by_id(id, "date") {
        Ok(CapabilityValue::String(date)) => date,
        other => panic!("the date field must publish `date`, got {other:?}"),
    };

    // Keyboard editing works section by section, so activating the day section is the documented
    // precondition: with no section active the arrows keep their historical no-op.
    rust_widgets::widget::runtime::with_widget_mut(id, |widget| {
        let field = (widget as &mut dyn std::any::Any)
            .downcast_mut::<DateEdit>()
            .expect("the mounted widget is a DateEdit");
        field.set_current_section(Some(DateSection::Day));
    });
    assert!(
        dispatch_event(id, &Event::KeyPress { key: key_codes::UP, modifiers: 0 }),
        "the arrow key must be delivered to the date field"
    );
    key(id, key_codes::ENTER);

    let after = match read_widget_property_by_id(id, "date") {
        Ok(CapabilityValue::String(date)) => date,
        other => panic!("the date field must publish `date`, got {other:?}"),
    };
    assert_ne!(after, before, "UP steps the active day section, so the committed date moves");
    clear_focus();
    unregister(id);
}
