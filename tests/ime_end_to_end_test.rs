// SPDX-FileCopyrightText: Copyright (c) 2026 Mike Li/Mikewolfli/Wei Li(mikewolfli@163.com)
// SPDX-License-Identifier: MIT

//! B32-S5-05: the IME matrix — composition, commit, cancellation and a commit that cannot apply.
//!
//! # The four cases, and why the last one is the interesting one
//!
//! An input method builds a composition (`ImePreedit`), commits it (`ImeCommit`), or withdraws it
//! by sending an empty preedit. Those three are exercised per control. The fourth — a commit that
//! the control **cannot apply**, because it became disabled or read-only while the composition was
//! open — is where every text control used to leak: the disabled/read-only guard returns before the
//! IME arms, so the composition stayed painted for text the document never received. That is a
//! visible artefact with no owner, and it is invisible to a test that only drives the happy path.
//!
//! Read back through the public composition accessors
//! ([`LineEdit::composition`](rust_widgets::widget::input_widgets::lineedit::LineEdit::composition),
//! `CodeEditor::preedit_text`, `MarkdownEditor::preedit_screen_rect`), so the assertions hold for
//! what a host can query, not for a private field.
//!
//! `#![cfg(full_widgets)]`: the editor and markdown controls are compiled out of a stripped profile.
//! Each editor section carries its own `feature = "code-editor"` / `feature = "markdown-editor"`
//! gate: the device profiles (`desktop`/`tablet`/`mobile`) do not imply the editor switches (only
//! `default` turns them on), so a matrix build of those profiles must still compile the LineEdit
//! half of this file.

#![cfg(full_widgets)]

use rust_widgets::core::{ObjectId, Rect};
use rust_widgets::event::Event;
use rust_widgets::widget::capability::{read_widget_property_by_id, CapabilityValue};
use rust_widgets::widget::runtime::{dispatch_event, register, unregister, with_widget};

fn preedit(id: ObjectId, text: &str) {
    let cursor = text.len();
    assert!(
        dispatch_event(id, &Event::ImePreedit { text: String::from(text), cursor: Some(cursor) }),
        "the preedit must be delivered"
    );
}

fn commit(id: ObjectId, text: &str) {
    assert!(
        dispatch_event(id, &Event::ImeCommit { text: String::from(text) }),
        "the commit must be delivered"
    );
}

fn text_property(id: ObjectId) -> String {
    match read_widget_property_by_id(id, "text") {
        Ok(CapabilityValue::String(text)) => text,
        other => panic!("the control must publish a string `text` property, got {other:?}"),
    }
}

fn disable(id: ObjectId) {
    rust_widgets::set_widget_enabled(id, false);
}

// ── LineEdit ───────────────────────────────────────────────────────────────

#[test]
fn a_line_edit_shows_and_commits_an_ime_composition() {
    use rust_widgets::widget::input_widgets::lineedit::LineEdit;

    let id = register(Box::new(LineEdit::new(Rect::new(0, 0, 200, 24)))).expect("registry");
    preedit(id, "にほん");
    let composition = with_widget(id, |widget| {
        (widget as &dyn std::any::Any)
            .downcast_ref::<LineEdit>()
            .and_then(|f| f.composition().map(str::to_string))
    })
    .flatten();
    assert_eq!(composition.as_deref(), Some("にほん"), "the composition is visible while open");
    assert_eq!(text_property(id), "", "a composition does not move the value");

    commit(id, "日本");
    assert_eq!(text_property(id), "日本", "the commit inserts its text");
    let after = with_widget(id, |widget| {
        (widget as &dyn std::any::Any).downcast_ref::<LineEdit>().map(|f| f.composition().is_some())
    })
    .flatten();
    assert_eq!(after, Some(false), "the commit ends the composition");
    unregister(id);
}

#[test]
fn an_empty_preedit_cancels_a_line_edit_composition() {
    use rust_widgets::widget::input_widgets::lineedit::LineEdit;

    let id = register(Box::new(LineEdit::new(Rect::new(0, 0, 200, 24)))).expect("registry");
    preedit(id, "にほん");
    preedit(id, "");
    let composition = with_widget(id, |widget| {
        (widget as &dyn std::any::Any).downcast_ref::<LineEdit>().map(|f| f.composition().is_some())
    })
    .flatten();
    assert_eq!(composition, Some(false), "an empty preedit is the IME withdrawing");
    assert_eq!(text_property(id), "", "a cancelled composition inserts nothing");
    unregister(id);
}

#[test]
fn a_commit_into_a_disabled_line_edit_leaves_no_composition() {
    use rust_widgets::widget::input_widgets::lineedit::LineEdit;

    let id = register(Box::new(LineEdit::new(Rect::new(0, 0, 200, 24)))).expect("registry");
    preedit(id, "にほん");
    disable(id);
    commit(id, "日本");

    assert_eq!(text_property(id), "", "a disabled field accepts no text");
    let composition = with_widget(id, |widget| {
        (widget as &dyn std::any::Any).downcast_ref::<LineEdit>().map(|f| f.composition().is_some())
    })
    .flatten();
    assert_eq!(
        composition,
        Some(false),
        "the composition must not outlive the commit it could not apply"
    );
    unregister(id);
}

#[test]
fn a_commit_into_a_read_only_line_edit_leaves_no_composition() {
    use rust_widgets::widget::input_widgets::lineedit::LineEdit;

    let id = register(Box::new(LineEdit::new(Rect::new(0, 0, 200, 24)))).expect("registry");
    preedit(id, "にほん");
    assert!(rust_widgets::set_widget_read_only(id, true), "the field publishes `read_only`");
    commit(id, "日本");

    assert_eq!(text_property(id), "", "a read-only field accepts no text");
    let composition = with_widget(id, |widget| {
        (widget as &dyn std::any::Any).downcast_ref::<LineEdit>().map(|f| f.composition().is_some())
    })
    .flatten();
    assert_eq!(composition, Some(false), "the composition is dropped with the session");
    unregister(id);
}

// ── CodeEditor ─────────────────────────────────────────────────────────────

#[cfg(feature = "code-editor")]
fn code_editor_preedit(id: ObjectId) -> Option<String> {
    with_widget(id, |widget| {
        (widget as &dyn std::any::Any)
            .downcast_ref::<rust_widgets::widget::special_widgets::code_editor::CodeEditor>()
            .and_then(|e| e.preedit_text().map(str::to_string))
    })
    .flatten()
}

#[cfg(feature = "code-editor")]
#[test]
fn a_code_editor_shows_commits_and_cancels_a_composition() {
    use rust_widgets::widget::special_widgets::code_editor::CodeEditor;

    let id = register(Box::new(CodeEditor::new(Rect::new(0, 0, 320, 200)))).expect("registry");
    preedit(id, "にほん");
    assert_eq!(code_editor_preedit(id).as_deref(), Some("にほん"), "the preedit is painted");
    assert_eq!(text_property(id), "", "no bytes are inserted before the commit");

    commit(id, "日本");
    assert_eq!(text_property(id), "日本");
    assert_eq!(code_editor_preedit(id), None, "the commit clears the preedit");

    preedit(id, "かな");
    preedit(id, "");
    assert_eq!(code_editor_preedit(id), None, "an empty preedit cancels the composition");
    unregister(id);
}

#[cfg(feature = "code-editor")]
#[test]
fn a_commit_into_a_disabled_code_editor_leaves_no_preedit() {
    use rust_widgets::widget::special_widgets::code_editor::CodeEditor;

    let id = register(Box::new(CodeEditor::new(Rect::new(0, 0, 320, 200)))).expect("registry");
    preedit(id, "にほん");
    disable(id);
    commit(id, "日本");

    assert_eq!(text_property(id), "", "a disabled editor inserts nothing");
    assert_eq!(code_editor_preedit(id), None, "the preedit does not survive its commit");
    unregister(id);
}

// ── MarkdownEditor ─────────────────────────────────────────────────────────

#[cfg(feature = "markdown-editor")]
#[test]
fn a_markdown_editor_shows_commits_and_cancels_a_composition() {
    use rust_widgets::widget::special_widgets::markdown_editor::MarkdownEditor;

    let id = register(Box::new(MarkdownEditor::new(Rect::new(0, 0, 400, 300)))).expect("registry");
    let preedit_rect = |id: ObjectId| {
        with_widget(id, |widget| {
            (widget as &dyn std::any::Any)
                .downcast_ref::<MarkdownEditor>()
                .and_then(|e| e.preedit_screen_rect())
        })
        .flatten()
    };

    preedit(id, "にほん");
    assert!(preedit_rect(id).is_some(), "an open composition has a candidate-window anchor");
    assert_eq!(text_property(id), "");

    commit(id, "日本");
    assert_eq!(text_property(id), "日本");
    assert!(preedit_rect(id).is_none(), "the commit ends the composition");

    preedit(id, "かな");
    preedit(id, "");
    assert!(preedit_rect(id).is_none(), "an empty preedit withdraws the composition");
    unregister(id);
}

#[cfg(feature = "markdown-editor")]
#[test]
fn a_commit_into_a_disabled_markdown_editor_leaves_no_preedit() {
    use rust_widgets::widget::special_widgets::markdown_editor::MarkdownEditor;

    let id = register(Box::new(MarkdownEditor::new(Rect::new(0, 0, 400, 300)))).expect("registry");
    preedit(id, "にほん");
    disable(id);
    commit(id, "日本");

    assert_eq!(text_property(id), "", "a disabled editor inserts nothing");
    let rect = with_widget(id, |widget| {
        (widget as &dyn std::any::Any)
            .downcast_ref::<MarkdownEditor>()
            .and_then(|e| e.preedit_screen_rect())
    })
    .flatten();
    assert!(rect.is_none(), "the composition is dropped with the session");
    unregister(id);
}
